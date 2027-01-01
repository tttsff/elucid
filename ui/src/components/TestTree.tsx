import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
} from 'react'
import {
  ChevronDown,
  ChevronRight,
  Circle,
  CircleCheck,
  CircleMinus,
  CircleStop,
  CircleX,
  Clock,
  LoaderCircle,
  TriangleAlert,
} from 'lucide-react'
import type {
  TestCatalog,
  TestProfile,
  TestScope,
  TestStatus,
} from '../types'
import type { TestTreeCounts, TestTreeNode } from '../testing/types'
import { testItemScope } from '../testing/testWorkspace'
import { Button } from './ui/button'

// oxlint-disable-next-line react/only-export-components -- shared status vocabulary
export const TEST_STATUS_LABELS: Record<TestStatus, string> = {
  notRun: 'Not run',
  queued: 'Queued',
  running: 'Running',
  passed: 'Passed',
  skipped: 'Skipped',
  failed: 'Failed',
  errored: 'Error',
  cancelled: 'Stopped',
}

// oxlint-disable-next-line react/only-export-components -- shared filter order
export const TEST_FILTER_STATUS_ORDER: TestStatus[] = [
  'notRun',
  'queued',
  'running',
  'passed',
  'skipped',
  'failed',
  'errored',
  'cancelled',
]

const CONTAINER_STATUS_ORDER: TestStatus[] = [
  'failed',
  'errored',
  'running',
  'queued',
  'cancelled',
  'skipped',
  'passed',
  'notRun',
]

function formatTestDuration(durationMs: number | null): string | null {
  if (
    durationMs === null ||
    !Number.isFinite(durationMs) ||
    durationMs < 0
  ) {
    return null
  }
  if (durationMs < 1000) return `${Math.round(durationMs)} ms`
  if (durationMs < 60_000) return `${(durationMs / 1000).toFixed(1)} s`
  const minutes = Math.floor(durationMs / 60_000)
  const seconds = Math.floor((durationMs % 60_000) / 1000)
  return `${minutes} m ${seconds} s`
}

function countParts(counts: TestTreeCounts): string[] {
  const parts: string[] = []
  for (const status of CONTAINER_STATUS_ORDER) {
    const count = counts[status] ?? 0
    if (count > 0) {
      parts.push(`${count} ${TEST_STATUS_LABELS[status].toLowerCase()}`)
    }
  }
  return parts
}

function visibleCountsSummary(counts: TestTreeCounts): string {
  if (counts.total === 0) return ''
  const failures = (counts.failed ?? 0) + (counts.errored ?? 0)
  if (failures > 0) {
    const suffix =
      counts.total > failures
        ? ` · ${counts.total} test${counts.total === 1 ? '' : 's'}`
        : ''
    return `${failures} failed${suffix}`
  }
  const parts = countParts(counts)
  if (parts.length === 1 && parts[0].startsWith(`${counts.total} `)) {
    return parts[0]
  }
  return [...parts, `${counts.total} test${counts.total === 1 ? '' : 's'}`].join(
    ' · ',
  )
}

function accessibleCountsSummary(counts: TestTreeCounts): string {
  if (counts.total === 0) return ''
  const parts = countParts(counts)
  const total = `${counts.total} test${counts.total === 1 ? '' : 's'}`
  if (parts.length === 1 && parts[0].startsWith(`${counts.total} `)) {
    return parts[0]
  }
  return [total, ...parts].join(', ')
}

function kindLabel(node: TestTreeNode): string {
  switch (node.kind) {
    case 'provider':
      return 'provider'
    case 'root':
      return 'root'
    case 'file':
      return 'file'
    case 'suite':
      return 'suite'
    case 'test':
      return 'test'
  }
}

function canSelect(node: TestTreeNode): boolean {
  return node.kind !== 'provider'
}

function hasKnownLocation(node: TestTreeNode): boolean {
  return Boolean(node.item?.location?.file)
}

function accessibleRowName(node: TestTreeNode): string {
  if (node.kind === 'provider') return `${node.label}, provider`
  const parts = [node.label, kindLabel(node)]
  if (node.kind === 'test' || node.children.length === 0) {
    parts.push(TEST_STATUS_LABELS[node.status])
  } else {
    const counts = accessibleCountsSummary(node.counts)
    if (counts) parts.push(counts)
  }
  if (node.active) parts.push('run active')
  const duration = formatTestDuration(node.durationMs)
  if (duration) parts.push(duration)
  if (node.item && !node.item.runnable) {
    parts.push('not individually runnable')
  }
  return parts.join(', ')
}

export function TestStatusGlyph({ status }: { status: TestStatus }) {
  switch (status) {
    case 'notRun':
      return <Circle size={14} aria-hidden="true" />
    case 'queued':
      return <Clock size={14} aria-hidden="true" />
    case 'running':
      return <LoaderCircle className="spin" size={14} aria-hidden="true" />
    case 'passed':
      return <CircleCheck size={14} aria-hidden="true" />
    case 'skipped':
      return <CircleMinus size={14} aria-hidden="true" />
    case 'failed':
      return <CircleX size={14} aria-hidden="true" />
    case 'errored':
      return <TriangleAlert size={14} aria-hidden="true" />
    case 'cancelled':
      return <CircleStop size={14} aria-hidden="true" />
  }
}

type MenuItem = {
  key: string
  label: string
  reason?: string | null
  disabled?: boolean
  onSelect: () => void
}

function MenuList({
  items,
  ariaLabel,
  onClose,
  style,
}: {
  items: MenuItem[]
  ariaLabel: string
  onClose: () => void
  style?: CSSProperties
}) {
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([])
  const menuRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    const enabled = items.findIndex((item) => !item.disabled)
    const target = enabled >= 0 ? enabled : items.length > 0 ? 0 : -1
    if (target >= 0) itemRefs.current[target]?.focus()
    else menuRef.current?.focus()
    // Focus the first usable item when the menu mounts.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  function focusIndex(index: number) {
    if (items.length === 0) return
    const bounded = ((index % items.length) + items.length) % items.length
    itemRefs.current[bounded]?.focus()
  }

  function handleKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      const current = itemRefs.current.findIndex(
        (item) => item === document.activeElement,
      )
      focusIndex(current + 1)
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      const current = itemRefs.current.findIndex(
        (item) => item === document.activeElement,
      )
      focusIndex(current < 0 ? items.length - 1 : current - 1)
    } else if (event.key === 'Home') {
      event.preventDefault()
      focusIndex(0)
    } else if (event.key === 'End') {
      event.preventDefault()
      focusIndex(items.length - 1)
    } else if (event.key === 'Escape') {
      event.preventDefault()
      onClose()
    } else if (event.key === 'Tab') {
      onClose()
    }
  }

  return (
    <div
      ref={menuRef}
      className="test-menu"
      role="menu"
      aria-label={ariaLabel}
      tabIndex={-1}
      style={style}
      onKeyDown={handleKeyDown}
    >
      {items.map((item, index) => (
        <button
          key={item.key}
          ref={(element) => {
            itemRefs.current[index] = element
          }}
          type="button"
          role="menuitem"
          className={`test-menu-item${item.disabled ? ' is-disabled' : ''}`}
          aria-disabled={item.disabled ? 'true' : undefined}
          tabIndex={-1}
          onClick={() => {
            if (item.disabled) return
            item.onSelect()
            onClose()
          }}
        >
          <span className="test-menu-item-label">{item.label}</span>
          {item.disabled && item.reason ? (
            <span className="test-menu-item-reason">{item.reason}</span>
          ) : null}
        </button>
      ))}
    </div>
  )
}

export type ProfileActionsMenuProps = {
  profiles: TestProfile[]
  ariaLabel: string
  onSelect: (profile: TestProfile) => void
  disabled?: boolean
  disabledReason?: string | null
  triggerLabel?: string
}

export function ProfileActionsMenu({
  profiles,
  ariaLabel,
  onSelect,
  disabled = false,
  disabledReason = null,
  triggerLabel,
}: ProfileActionsMenuProps) {
  const [open, setOpen] = useState(false)
  const triggerRef = useRef<HTMLButtonElement | null>(null)
  const menuId = useId()
  const visibleProfiles = useMemo(
    () =>
      profiles.filter(
        (profile) => profile.kind !== 'debug' || profile.supported,
      ),
    [profiles],
  )

  useEffect(() => {
    if (!open) return
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target
      if (!(target instanceof Node)) return
      if (triggerRef.current?.contains(target)) return
      if (target instanceof Element && target.closest('.test-menu')) return
      setOpen(false)
    }
    document.addEventListener('pointerdown', handlePointerDown)
    return () => document.removeEventListener('pointerdown', handlePointerDown)
  }, [open])

  if (visibleProfiles.length === 0) return null

  const items: MenuItem[] = visibleProfiles.map((profile) => ({
    key: profile.id,
    label: profile.label,
    reason: profile.supported
      ? null
      : (profile.reason ?? 'Not supported for this project.'),
    disabled: !profile.supported,
    onSelect: () => onSelect(profile),
  }))

  return (
    <span className="test-profile-menu">
      <Button
        ref={triggerRef}
        type="button"
        variant="ghost"
        size="sm"
        aria-label={triggerLabel ? undefined : ariaLabel}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        title={disabled ? (disabledReason ?? ariaLabel) : ariaLabel}
        disabled={disabled}
        onClick={() => setOpen((value) => !value)}
      >
        {triggerLabel ?? 'Profiles'}
        <ChevronDown size={12} aria-hidden="true" />
      </Button>
      {open ? (
        <div id={menuId}>
          <MenuList
            items={items}
            ariaLabel={ariaLabel}
            style={{
              position: 'absolute',
              right: 0,
              top: 'calc(100% + 4px)',
            }}
            onClose={() => {
              setOpen(false)
              triggerRef.current?.focus()
            }}
          />
        </div>
      ) : null}
    </span>
  )
}

export type TestTreeProps = {
  nodes: TestTreeNode[]
  catalog: TestCatalog | null
  selectedTestId: string | null
  profilesByRoot: Record<string, TestProfile[]>
  onSelectTest: (itemId: string | null) => void
  onRevealTest: (itemId: string) => void
  onProfileAction: (
    rootId: string,
    scope: TestScope,
    profileId: string,
  ) => void
  expandAll?: boolean
}

type VisibleRow = {
  node: TestTreeNode
  level: number
  parentKey: string | null
  posinset: number
  setsize: number
  hasChildren: boolean
  expanded: boolean
}

function visibleRows(
  nodes: TestTreeNode[],
  isExpanded: (node: TestTreeNode) => boolean,
): VisibleRow[] {
  const rows: VisibleRow[] = []
  const walk = (
    list: TestTreeNode[],
    level: number,
    parentKey: string | null,
  ) => {
    list.forEach((node, index) => {
      const hasChildren = node.children.length > 0
      const expanded = hasChildren && isExpanded(node)
      rows.push({
        node,
        level,
        parentKey,
        posinset: index + 1,
        setsize: list.length,
        hasChildren,
        expanded,
      })
      if (hasChildren && expanded) {
        walk(node.children, level + 1, node.key)
      }
    })
  }
  walk(nodes, 1, null)
  return rows
}

function defaultExpanded(node: TestTreeNode): boolean {
  return node.kind === 'provider' || node.kind === 'root'
}

function nodeScope(node: TestTreeNode, catalog: TestCatalog | null): TestScope | null {
  if (node.kind === 'provider') return null
  if (node.kind === 'root') return { type: 'all' }
  if (!node.item || !node.item.runnable) return null
  return testItemScope(node.item, catalog)
}

function profilesForNode(
  node: TestTreeNode,
  profilesByRoot: Record<string, TestProfile[]>,
): TestProfile[] {
  if (!node.rootId || node.kind === 'provider') return []
  return (profilesByRoot[node.rootId] ?? []).filter(
    (profile) => profile.kind !== 'debug' || profile.supported,
  )
}

export function TestTree({
  nodes,
  catalog,
  selectedTestId,
  profilesByRoot,
  onSelectTest,
  onRevealTest,
  onProfileAction,
  expandAll = false,
}: TestTreeProps) {
  const [userExpanded, setUserExpanded] = useState<Record<string, boolean>>({})
  const [focusedKey, setFocusedKey] = useState<string | null>(null)
  const [menu, setMenu] = useState<{
    node: TestTreeNode
    x: number
    y: number
    returnKey: string
  } | null>(null)
  const rowRefs = useRef(new Map<string, HTMLDivElement>())
  const treeRef = useRef<HTMLDivElement | null>(null)
  const menuRef = useRef<HTMLDivElement | null>(null)
  const hadTreeFocusRef = useRef(false)
  const treeId = useId()

  useEffect(() => {
    if (!menu) return
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target
      if (!(target instanceof Node)) return
      if (menuRef.current?.contains(target)) return
      setMenu(null)
    }
    document.addEventListener('pointerdown', handlePointerDown)
    return () => document.removeEventListener('pointerdown', handlePointerDown)
  }, [menu])

  const isExpanded = (node: TestTreeNode) => {
    if (node.children.length === 0) return false
    if (expandAll) return true
    return userExpanded[node.key] ?? defaultExpanded(node)
  }

  const rows = visibleRows(nodes, isExpanded)
  const visibleKeys = useMemo(
    () => new Set(rows.map((row) => row.node.key)),
    [rows],
  )
  const rememberedParentsRef = useRef(new Map<string, string | null>())
  const currentParentByKey = useMemo(() => {
    const parents = new Map<string, string | null>()
    const walk = (list: TestTreeNode[], parent: string | null) => {
      for (const node of list) {
        parents.set(node.key, parent)
        walk(node.children, node.key)
      }
    }
    walk(nodes, null)
    return parents
  }, [nodes])

  useEffect(() => {
    for (const [key, parent] of currentParentByKey) {
      rememberedParentsRef.current.set(key, parent)
    }
  }, [currentParentByKey])

  const tabStopKey = focusedKey && visibleKeys.has(focusedKey)
    ? focusedKey
    : (rows[0]?.node.key ?? null)

  useEffect(() => {
    if (focusedKey && visibleKeys.has(focusedKey)) return
    if (rows.length === 0) {
      if (focusedKey !== null) {
        // oxlint-disable-next-line react/set-state-in-effect -- keep the roving tab stop valid when rows disappear
        setFocusedKey(null)
      }
      return
    }
    let replacement = focusedKey
    const rememberedParents = rememberedParentsRef.current
    while (replacement) {
      if (!rememberedParents.has(replacement)) break
      replacement = rememberedParents.get(replacement) ?? null
      if (replacement && visibleKeys.has(replacement)) break
    }
    if (!replacement && selectedTestId && visibleKeys.has(selectedTestId)) {
      replacement = selectedTestId
    }
    if (!replacement) replacement = rows[0]?.node.key ?? null
    if (replacement !== focusedKey) {
      // oxlint-disable-next-line react/set-state-in-effect -- repair focus after a row is removed or filtered
      setFocusedKey(replacement)
      if (hadTreeFocusRef.current && replacement) {
        rowRefs.current.get(replacement)?.focus()
      }
    }
  }, [focusedKey, rows, selectedTestId, visibleKeys])

  function focusRow(key: string) {
    setFocusedKey(key)
    rowRefs.current.get(key)?.focus()
  }

  function toggle(node: TestTreeNode) {
    if (node.children.length === 0) return
    if (expandAll) return
    setUserExpanded((previous) => ({
      ...previous,
      [node.key]: !(previous[node.key] ?? defaultExpanded(node)),
    }))
  }

  function selectRow(node: TestTreeNode) {
    if (!canSelect(node)) return
    setFocusedKey(node.key)
    onSelectTest(node.key)
  }

  function revealRow(node: TestTreeNode) {
    if (!node.item || !hasKnownLocation(node)) return
    onRevealTest(node.item.id)
  }

  function menuItemsFor(node: TestTreeNode): MenuItem[] {
    if (node.kind === 'provider') return []
    const items: MenuItem[] = []
    const scope = nodeScope(node, catalog)
    if (scope) {
      const profiles = profilesForNode(node, profilesByRoot)
      for (const profile of profiles) {
        items.push({
          key: `profile:${profile.id}`,
          label: profile.label,
          reason: profile.supported
            ? null
            : (profile.reason ?? 'Not supported for this project.'),
          disabled: !profile.supported,
          onSelect: () => onProfileAction(node.rootId, scope, profile.id),
        })
      }
      if (profiles.length === 0) {
        items.push({
          key: 'no-profiles',
          label: 'No test profiles are available',
          disabled: true,
          onSelect: () => undefined,
        })
      }
    } else if (node.item && !node.item.runnable) {
      items.push({
        key: 'not-runnable',
        label: 'Not individually runnable',
        reason: 'Runs only as part of its configured command.',
        disabled: true,
        onSelect: () => undefined,
      })
    }
    if (node.item && hasKnownLocation(node)) {
      items.push({
        key: 'reveal',
        label: 'Reveal in editor',
        onSelect: () => onRevealTest(node.item!.id),
      })
    }
    return items
  }

  function openMenuFor(node: TestTreeNode, x: number, y: number) {
    if (menuItemsFor(node).length === 0) return
    setFocusedKey(node.key)
    setMenu({ node, x, y, returnKey: node.key })
  }

  function handleKeyDown(
    event: ReactKeyboardEvent<HTMLDivElement>,
    row: VisibleRow,
  ) {
    const index = rows.findIndex(
      (candidate) => candidate.node.key === row.node.key,
    )
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      if (index < rows.length - 1) focusRow(rows[index + 1].node.key)
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      if (index > 0) focusRow(rows[index - 1].node.key)
    } else if (event.key === 'Home') {
      event.preventDefault()
      if (rows.length > 0) focusRow(rows[0].node.key)
    } else if (event.key === 'End') {
      event.preventDefault()
      if (rows.length > 0) focusRow(rows[rows.length - 1].node.key)
    } else if (event.key === 'ArrowRight') {
      event.preventDefault()
      if (row.hasChildren) {
        if (!row.expanded) toggle(row.node)
        else focusRow(row.node.children[0].key)
      }
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault()
      if (row.hasChildren && row.expanded) toggle(row.node)
      else if (row.parentKey) focusRow(row.parentKey)
    } else if (event.key === ' ') {
      event.preventDefault()
      selectRow(row.node)
    } else if (event.key === 'Enter') {
      event.preventDefault()
      if (row.hasChildren) toggle(row.node)
      else revealRow(row.node)
    } else if (
      (event.key === 'F10' && event.shiftKey) ||
      event.key === 'ContextMenu'
    ) {
      event.preventDefault()
      const rect = rowRefs.current
        .get(row.node.key)
        ?.getBoundingClientRect()
      openMenuFor(
        row.node,
        rect?.left ?? 0,
        rect?.bottom ?? 0,
      )
    }
  }

  function closeMenu(returnFocus = true) {
    const key = menu?.returnKey
    setMenu(null)
    if (returnFocus && key) rowRefs.current.get(key)?.focus()
  }

  const menuItems = menu ? menuItemsFor(menu.node) : []

  return (
    <div className="test-tree-scroll">
      <div
        role="tree"
        id={treeId}
        aria-label="Tests in project"
        className="test-tree"
        ref={treeRef}
        onFocusCapture={() => {
          hadTreeFocusRef.current = true
        }}
        onBlurCapture={(event) => {
          const next = event.relatedTarget
          if (
            next instanceof Node &&
            treeRef.current &&
            !treeRef.current.contains(next)
          ) {
            hadTreeFocusRef.current = false
          }
        }}
      >
        {rows.map((row) => {
          const node = row.node
          const selected = node.key === selectedTestId
          const duration = formatTestDuration(node.durationMs)
          const counts = visibleCountsSummary(node.counts)
          const showCounts =
            node.kind !== 'test' && node.children.length > 0 && counts !== ''
          return (
            <div
              key={node.key}
              ref={(element) => {
                if (element) rowRefs.current.set(node.key, element)
                else rowRefs.current.delete(node.key)
              }}
              role="treeitem"
              aria-label={accessibleRowName(node)}
              aria-level={row.level}
              aria-posinset={row.posinset}
              aria-setsize={row.setsize}
              aria-expanded={row.hasChildren ? row.expanded : undefined}
              aria-selected={canSelect(node) ? selected : undefined}
              aria-description={
                node.item && !node.item.runnable
                  ? 'Runs only as part of its configured command.'
                  : undefined
              }
              tabIndex={node.key === tabStopKey ? 0 : -1}
              className={`test-tree-row test-tree-row--${node.status}${
                selected ? ' is-selected' : ''
              }${node.active ? ' is-active' : ''}${
                node.kind === 'provider' ? ' is-provider' : ''
              }`}
              style={{ paddingLeft: `${8 + (row.level - 1) * 12}px` }}
              title={`${node.label} — ${TEST_STATUS_LABELS[node.status]}`}
              onClick={() => {
                setFocusedKey(node.key)
                if (node.kind === 'provider') toggle(node)
                else selectRow(node)
              }}
              onDoubleClick={() => {
                if (row.hasChildren) toggle(node)
                else revealRow(node)
              }}
              onContextMenu={(event: ReactMouseEvent<HTMLDivElement>) => {
                if (node.kind === 'provider') return
                event.preventDefault()
                openMenuFor(node, event.clientX, event.clientY)
              }}
              onKeyDown={(event) => handleKeyDown(event, row)}
              onFocus={() => setFocusedKey(node.key)}
            >
              {row.hasChildren ? (
                <span className="test-tree-chevron" aria-hidden="true">
                  {row.expanded ? (
                    <ChevronDown size={12} />
                  ) : (
                    <ChevronRight size={12} />
                  )}
                </span>
              ) : (
                <span className="test-tree-chevron" aria-hidden="true" />
              )}
              <span
                className={`test-tree-status test-tree-status--${node.status}`}
              >
                <TestStatusGlyph status={node.status} />
              </span>
              <span className="test-tree-label">{node.label}</span>
              {showCounts ? (
                <span className="test-tree-meta test-tree-counts">
                  {counts}
                </span>
              ) : null}
              {duration ? (
                <span className="test-tree-meta test-tree-duration">
                  {duration}
                </span>
              ) : null}
              {node.active && node.status !== 'running' ? (
                <LoaderCircle
                  className="spin test-tree-activity"
                  size={12}
                  aria-hidden="true"
                />
              ) : null}
            </div>
          )
        })}
      </div>
      {menu ? (
        <div ref={menuRef}>
          <MenuList
            items={menuItems}
            ariaLabel={`Test actions for ${menu.node.label}`}
            style={{ position: 'fixed', left: menu.x, top: menu.y }}
            onClose={() => closeMenu()}
          />
        </div>
      ) : null}
    </div>
  )
}
