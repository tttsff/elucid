import {
  Prec,
  RangeSet,
  RangeSetBuilder,
  type Extension,
  type Text,
} from '@codemirror/state'
import {
  Decoration,
  EditorView,
  GutterMarker,
  ViewPlugin,
  WidgetType,
  gutter,
  keymap,
  type DecorationSet,
} from '@codemirror/view'
import type {
  TestCatalog,
  TestItem,
  TestProfile,
  TestStatus,
} from '../types'
import type { TestItemOwner } from '../testing/types'

/**
 * A single test/suite item known to live on a line of the active file.
 *
 * Locations always come from the catalog/provider. The UI never derives a line
 * or column from a label, a test name or a Cargo target name; Cargo tests whose
 * provider could not attach a source location simply have no decoration and
 * are not resolvable by file/cursor (the documented Cargo fallback is "explain,
 * never guess").
 */
export type TestEditorDecoration = {
  id: string
  label: string
  line: number
  column?: number
  status: TestStatus
  runnable: boolean
  profiles: TestProfile[]
}

export type CodeEditorReveal = {
  line: number
  column?: number
  token: number
}

export type TestDecorationSource = {
  catalog: TestCatalog | null
  owners: Record<string, TestItemOwner>
  file: string | null
  profilesByRoot: Record<string, TestProfile[]>
}

export type TestDecorationGroup = {
  line: number
  items: TestEditorDecoration[]
  status: TestStatus
}

export type TestMenuAnchor = { x: number; y: number }

export type TestMenuRequest = {
  items: TestEditorDecoration[]
  line: number
  anchor: TestMenuAnchor
  returnFocus: HTMLElement | null
  /** Gutter control that opened the menu, when the menu came from a gutter button. */
  returnFocusControl?: TestGutterFocusControl
}

export type TestDecorationCallbacks = {
  runTest: (itemId: string, profileId: string) => void
  openTest: (itemId: string) => void
  openMenu: (request: TestMenuRequest) => void
}

/** Human names for statuses; status is never conveyed by colour alone. */
export const TEST_STATUS_LABELS: Record<TestStatus, string> = {
  notRun: 'Not run',
  queued: 'Queued',
  running: 'Running',
  passed: 'Passed',
  skipped: 'Skipped',
  failed: 'Failed',
  cancelled: 'Stopped',
  errored: 'Error',
}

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

const STATUS_GLYPHS: Record<TestStatus, string> = {
  notRun: '○',
  queued: '◔',
  running: '◌',
  passed: '✓',
  skipped: '−',
  failed: '✕',
  cancelled: '■',
  errored: '⚠',
}

export function testStatusLabel(status: TestStatus): string {
  return TEST_STATUS_LABELS[status] ?? status
}

export function testStatusGlyph(status: TestStatus): string {
  return STATUS_GLYPHS[status] ?? '○'
}

export function aggregateTestStatus(statuses: TestStatus[]): TestStatus {
  for (const status of STATUS_PRIORITY) {
    if (statuses.includes(status)) return status
  }
  return 'notRun'
}

function isKnownLine(value: unknown): value is number {
  return (
    typeof value === 'number' &&
    Number.isFinite(value) &&
    Number.isInteger(value) &&
    value > 0
  )
}

function knownColumn(value: number | null | undefined): number | undefined {
  if (
    typeof value === 'number' &&
    Number.isFinite(value) &&
    Number.isInteger(value) &&
    value > 0
  ) {
    return value
  }
  return undefined
}

function isDecoratedKind(item: TestItem): boolean {
  return item.kind === 'test' || item.kind === 'suite'
}

/**
 * Build the active file's decoration list from the catalog and the unfiltered
 * owner map. Only catalog test/suite items with a provider location in this
 * file are included; located non-runnable CTRF items are kept so their status
 * can be shown without offering a run action. File/root/provider/synthetic
 * items, other files, unknown lines and raw ids only known from results are
 * excluded.
 */
export function buildTestDecorations({
  catalog,
  owners,
  file,
  profilesByRoot,
}: TestDecorationSource): TestEditorDecoration[] {
  if (!catalog || !file) return []
  const rootsById = new Map(catalog.roots.map((root) => [root.id, root]))
  const byLine = new Map<number, TestEditorDecoration[]>()
  for (const item of catalog.items) {
    if (!isDecoratedKind(item)) continue
    const location = item.location
    if (!location || location.file !== file) continue
    if (!isKnownLine(location.line)) continue
    const profiles =
      profilesByRoot[item.rootId] ?? rootsById.get(item.rootId)?.profiles ?? []
    const decoration: TestEditorDecoration = {
      id: item.id,
      label: item.label,
      line: location.line,
      status: owners[item.id]?.status ?? 'notRun',
      runnable: item.runnable,
      profiles: [...profiles],
    }
    const column = knownColumn(location.column)
    if (column !== undefined) decoration.column = column
    const line = byLine.get(location.line)
    if (line) line.push(decoration)
    else byLine.set(location.line, [decoration])
  }
  return [...byLine.entries()]
    .sort(([left], [right]) => left - right)
    .flatMap(([, items]) => items)
}

export function groupTestDecorationsByLine(
  decorations: TestEditorDecoration[],
): TestDecorationGroup[] {
  const byLine = new Map<number, TestEditorDecoration[]>()
  for (const decoration of decorations) {
    if (!isKnownLine(decoration.line)) continue
    const line = byLine.get(decoration.line)
    if (line) line.push(decoration)
    else byLine.set(decoration.line, [decoration])
  }
  return [...byLine.entries()]
    .sort(([left], [right]) => left - right)
    .map(([line, items]) => ({
      line,
      items,
      status: aggregateTestStatus(items.map((item) => item.status)),
    }))
}

export function testDecorationProfiles(
  decoration: TestEditorDecoration,
): TestProfile[] {
  return decoration.profiles.filter(
    (profile) => profile.kind !== 'debug' || profile.supported,
  )
}

export function defaultRunProfile(
  decoration: TestEditorDecoration,
): TestProfile | null {
  return (
    decoration.profiles.find(
      (profile) => profile.kind === 'run' && profile.supported,
    ) ?? null
  )
}

function inFile(item: TestItem, file: string): boolean {
  return item.location?.file === file
}

/**
 * Exact-line candidates for test-at-cursor. Test-kind items supersede suites at
 * the same line; if no test is known at that line the suites are used. This is
 * intentionally the same exact-location rule as decorations: no nearest-line
 * or label matching, and Cargo items without a location are unresolvable.
 */
export function testItemsAtLine(
  catalog: TestCatalog | null,
  file: string | null,
  line: number | null,
): TestItem[] {
  if (!catalog || !file || !isKnownLine(line)) return []
  const candidates = catalog.items.filter(
    (item) =>
      isDecoratedKind(item) &&
      inFile(item, file) &&
      item.location?.line === line,
  )
  const tests = candidates.filter((item) => item.kind === 'test')
  return tests.length > 0 ? tests : candidates
}

export function runnableTestItemsAtLine(
  catalog: TestCatalog | null,
  file: string | null,
  line: number | null,
): TestItem[] {
  return testItemsAtLine(catalog, file, line).filter((item) => item.runnable)
}

/** Runnable (or all) file-scope targets: tests, suites and located File items. */
export function testFileTargets(
  catalog: TestCatalog | null,
  file: string | null,
): TestItem[] {
  if (!catalog || !file) return []
  return catalog.items.filter(
    (item) =>
      (item.kind === 'test' ||
        item.kind === 'suite' ||
        item.kind === 'file') &&
      inFile(item, file),
  )
}

export function runnableTestFileTargets(
  catalog: TestCatalog | null,
  file: string | null,
): TestItem[] {
  return testFileTargets(catalog, file).filter((item) => item.runnable)
}

/**
 * Convert a 1-based provider line/column to a selection range, clamped to the
 * document. A whole line is selected when no column is supplied; with a column
 * the selection runs from that column to the end of the line. Missing or
 * non-positive lines are a no-op so an unknown location is never guessed.
 */
export function computeRevealSelection(
  doc: Text,
  line: number,
  column?: number | null,
): { from: number; to: number } | null {
  if (typeof line !== 'number' || !Number.isFinite(line) || line < 1) {
    return null
  }
  const lines = Math.max(1, doc.lines)
  const lineNumber = Math.min(Math.max(Math.floor(line), 1), lines)
  const target = doc.line(lineNumber)
  let from = target.from
  if (
    typeof column === 'number' &&
    Number.isFinite(column) &&
    column >= 1
  ) {
    from = target.from + Math.min(Math.floor(column) - 1, target.length)
  }
  return { from, to: target.to }
}

function groupKey(group: TestDecorationGroup): string {
  return `${group.line}|${group.items
    .map((item) =>
      [
        item.id,
        item.label,
        item.status,
        item.runnable ? '1' : '0',
        item.profiles
          .map(
            (profile) =>
              `${profile.id}:${profile.kind}:${profile.supported ? '1' : '0'}`,
          )
          .join(','),
      ].join('\u0001'),
    )
    .join('\u0002')}`
}

function describeStatus(group: TestDecorationGroup): string {
  return group.items
    .map(
      (item) =>
        `${item.label}: ${testStatusLabel(item.status)}${
          item.runnable ? '' : ', not individually runnable'
        }`,
    )
    .join('; ')
}

function groupLabel(group: TestDecorationGroup): string {
  return group.items.length === 1
    ? `${group.items[0].label}, ${testStatusLabel(group.items[0].status)}`
    : `${group.items.length} test definitions at line ${group.line}: ${describeStatus(group)}`
}

function menuEligible(group: TestDecorationGroup): boolean {
  return group.items.some(
    (item) =>
      item.runnable && testDecorationProfiles(item).length > 0,
  )
}

function glyphForGroup(group: TestDecorationGroup): string {
  if (group.status === 'notRun' && group.items.some((item) => item.runnable)) {
    return '▶'
  }
  return testStatusGlyph(group.status)
}

function makeButton(
  className: string,
  ariaLabel: string,
  title: string,
  options: { preventFocus?: boolean } = {},
): HTMLButtonElement {
  const button = document.createElement('button')
  button.type = 'button'
  button.className = className
  button.setAttribute('aria-label', ariaLabel)
  button.title = title
  if (options.preventFocus) {
    // Pointer activation of the primary run action must not move focus or the
    // caret away from the editor; keyboard activation still works normally.
    button.addEventListener('mousedown', (event) => {
      event.preventDefault()
    })
  }
  return button
}

function appendGlyph(
  parent: HTMLElement,
  glyph: string,
  status: TestStatus,
): void {
  const span = document.createElement('span')
  span.className = `cm-test-gutter-glyph is-${status}`
  span.setAttribute('aria-hidden', 'true')
  span.textContent = glyph
  parent.appendChild(span)
}

function renderGutterMarker(
  group: TestDecorationGroup,
  callbacks: TestDecorationCallbacks,
): HTMLElement {
  const root = document.createElement('div')
  root.className = 'cm-test-gutter-marker'
  root.dataset.testLine = String(group.line)
  root.dataset.testCount = String(group.items.length)

  const single = group.items.length === 1 ? group.items[0] : null
  const runProfile =
    single && single.runnable ? defaultRunProfile(single) : null

  if (single && runProfile) {
    const runButton = makeButton(
      'cm-test-gutter-button cm-test-gutter-run',
      `Run ${single.label}, ${testStatusLabel(single.status)}`,
      `Run ${single.label}`,
      { preventFocus: true },
    )
    appendGlyph(
      runButton,
      single.status === 'notRun' ? '▶' : testStatusGlyph(single.status),
      single.status,
    )
    runButton.addEventListener('click', (event) => {
      event.preventDefault()
      event.stopPropagation()
      callbacks.runTest(single.id, runProfile.id)
    })
    root.appendChild(runButton)
    if (
      testDecorationProfiles(single).length > 0 &&
      single.runnable
    ) {
      const menuButton = makeButton(
        'cm-test-gutter-button cm-test-gutter-menu-trigger',
        `Test actions for ${single.label}, ${testStatusLabel(single.status)}`,
        `Test actions for ${single.label}`,
      )
      menuButton.setAttribute('aria-haspopup', 'menu')
      menuButton.textContent = '▾'
      menuButton.addEventListener('click', (event) => {
        event.preventDefault()
        event.stopPropagation()
        const rect = menuButton.getBoundingClientRect()
        callbacks.openMenu({
          items: group.items,
          line: group.line,
          anchor: { x: rect.left, y: rect.bottom + 4 },
          returnFocus: menuButton,
          returnFocusControl: 'menu',
        })
      })
      root.appendChild(menuButton)
    }
    return root
  }

  if (single) {
    const badge = document.createElement('span')
    badge.className = 'cm-test-gutter-status'
    badge.setAttribute('role', 'img')
    badge.setAttribute(
      'aria-label',
      `${single.label}: ${testStatusLabel(single.status)}${
        single.runnable ? '' : ', not individually runnable'
      }`,
    )
    badge.title = `${single.label} — ${testStatusLabel(single.status)}${
      single.runnable ? '' : ' (runs only as part of its configured command)'
    }`
    appendGlyph(badge, testStatusGlyph(single.status), single.status)
    root.appendChild(badge)
    if (
      single.runnable &&
      testDecorationProfiles(single).length > 0
    ) {
      const menuButton = makeButton(
        'cm-test-gutter-button cm-test-gutter-menu-trigger',
        `Test actions for ${single.label}, ${testStatusLabel(single.status)}`,
        `Test actions for ${single.label}`,
      )
      menuButton.setAttribute('aria-haspopup', 'menu')
      menuButton.textContent = '▾'
      menuButton.addEventListener('click', (event) => {
        event.preventDefault()
        event.stopPropagation()
        const rect = menuButton.getBoundingClientRect()
        callbacks.openMenu({
          items: group.items,
          line: group.line,
          anchor: { x: rect.left, y: rect.bottom + 4 },
          returnFocus: menuButton,
          returnFocusControl: 'menu',
        })
      })
      root.appendChild(menuButton)
    }
    return root
  }

  if (menuEligible(group)) {
    const menuButton = makeButton(
      'cm-test-gutter-button cm-test-gutter-aggregate',
      `Test actions for ${groupLabel(group)}`,
      `Test actions for ${groupLabel(group)}`,
    )
    menuButton.setAttribute('aria-haspopup', 'menu')
    appendGlyph(menuButton, glyphForGroup(group), group.status)
    const chevron = document.createElement('span')
    chevron.className = 'cm-test-gutter-chevron'
    chevron.setAttribute('aria-hidden', 'true')
    chevron.textContent = '▾'
    menuButton.appendChild(chevron)
    menuButton.addEventListener('click', (event) => {
      event.preventDefault()
      event.stopPropagation()
      const rect = menuButton.getBoundingClientRect()
      callbacks.openMenu({
        items: group.items,
        line: group.line,
        anchor: { x: rect.left, y: rect.bottom + 4 },
        returnFocus: menuButton,
        returnFocusControl: 'aggregate',
      })
    })
    root.appendChild(menuButton)
    return root
  }

  const badge = document.createElement('span')
  badge.className = 'cm-test-gutter-status'
  badge.setAttribute('role', 'img')
  badge.setAttribute('aria-label', groupLabel(group))
  badge.title = groupLabel(group)
  appendGlyph(badge, testStatusGlyph(group.status), group.status)
  root.appendChild(badge)
  return root
}

class TestLineMarker extends GutterMarker {
  readonly key: string
  private readonly group: TestDecorationGroup
  private readonly callbacks: TestDecorationCallbacks

  constructor(
    group: TestDecorationGroup,
    callbacks: TestDecorationCallbacks,
  ) {
    super()
    this.group = group
    this.callbacks = callbacks
    this.key = groupKey(group)
  }

  eq(other: GutterMarker): boolean {
    return other instanceof TestLineMarker && other.key === this.key
  }

  toDOM(): Node {
    return renderGutterMarker(this.group, this.callbacks)
  }
}

function failureKey(items: TestEditorDecoration[], line: number): string {
  return `${line}|${items
    .filter((item) => item.status === 'failed' || item.status === 'errored')
    .map((item) => `${item.id}:${item.status}`)
    .join(',')}`
}

class TestFailureWidget extends WidgetType {
  readonly key: string
  private readonly items: TestEditorDecoration[]
  private readonly line: number
  private readonly callbacks: TestDecorationCallbacks

  constructor(
    items: TestEditorDecoration[],
    line: number,
    callbacks: TestDecorationCallbacks,
  ) {
    super()
    this.items = items
    this.line = line
    this.callbacks = callbacks
    this.key = failureKey(items, line)
  }

  eq(other: WidgetType): boolean {
    return other instanceof TestFailureWidget && other.key === this.key
  }

  toDOM(): HTMLElement {
    const container = document.createElement('span')
    container.className = 'cm-test-failure-widget'
    container.dataset.testLine = String(this.line)
    for (const item of this.items) {
      if (item.status !== 'failed' && item.status !== 'errored') continue
      const chip = makeButton(
        'cm-test-failure-chip',
        `Open failure for ${item.label}`,
        `${item.label} — ${testStatusLabel(item.status)}`,
      )
      chip.addEventListener('click', (event) => {
        event.preventDefault()
        event.stopPropagation()
        this.callbacks.openTest(item.id)
      })
      const glyph = document.createElement('span')
      glyph.className = 'cm-test-failure-glyph'
      glyph.setAttribute('aria-hidden', 'true')
      glyph.textContent = testStatusGlyph(item.status)
      const text = document.createElement('span')
      text.textContent = `${testStatusLabel(item.status)} — Open failure`
      chip.appendChild(glyph)
      chip.appendChild(text)
      container.appendChild(chip)
    }
    return container
  }
}

function buildGutterMarkers(
  view: EditorView,
  groups: TestDecorationGroup[],
  callbacks: TestDecorationCallbacks,
): RangeSet<GutterMarker> {
  const builder = new RangeSetBuilder<GutterMarker>()
  const doc = view.state.doc
  for (const group of groups) {
    if (group.line > doc.lines) continue
    const line = doc.line(group.line)
    builder.add(
      line.from,
      line.from,
      new TestLineMarker(group, callbacks),
    )
  }
  return builder.finish()
}

function lineAtEvent(
  view: EditorView,
  event: Event,
): { line: number; anchor: TestMenuAnchor } | null {
  const mouse = event instanceof MouseEvent ? event : null
  const hasPointer =
    mouse !== null && (mouse.clientX !== 0 || mouse.clientY !== 0)
  if (hasPointer && mouse) {
    const pos = view.posAtCoords({ x: mouse.clientX, y: mouse.clientY })
    if (pos !== null) {
      const line = view.state.doc.lineAt(pos)
      return {
        line: line.number,
        anchor: { x: mouse.clientX, y: mouse.clientY + 4 },
      }
    }
  }
  const head = view.state.selection.main.head
  const line = view.state.doc.lineAt(head)
  return { line: line.number, anchor: { x: 0, y: 0 } }
}

function groupForLine(
  groups: TestDecorationGroup[],
  line: number,
): TestDecorationGroup | null {
  return groups.find((group) => group.line === line) ?? null
}

/**
 * CodeMirror hides all gutters from the accessibility tree (line numbers are
 * intentionally decorative). Test gutter controls are real actions, so expose
 * only our gutter and keep every other gutter hidden.
 */
export function syncTestGutterAccessibility(view: EditorView): void {
  const gutters = view.dom.querySelector<HTMLElement>('.cm-gutters')
  if (!gutters) return
  const testGutter = gutters.querySelector('.cm-test-gutter')
  if (!testGutter) {
    if (gutters.getAttribute('aria-hidden') !== 'true') {
      gutters.setAttribute('aria-hidden', 'true')
    }
    return
  }
  if (gutters.getAttribute('aria-hidden') !== 'false') {
    gutters.setAttribute('aria-hidden', 'false')
  }
  for (const child of Array.from(gutters.children)) {
    if (!(child instanceof HTMLElement)) continue
    if (child.classList.contains('cm-test-gutter')) {
      child.removeAttribute('aria-hidden')
    } else if (child.getAttribute('aria-hidden') !== 'true') {
      child.setAttribute('aria-hidden', 'true')
    }
  }
}

export type TestGutterFocusControl = 'run' | 'menu' | 'aggregate' | 'button'

export type TestMarkerFocus =
  | { area: 'gutter'; line: number; control: TestGutterFocusControl }
  | { area: 'failure'; label: string; line: number | null }

function gutterFocusControl(element: HTMLElement): TestGutterFocusControl {
  if (element.classList.contains('cm-test-gutter-run')) return 'run'
  if (element.classList.contains('cm-test-gutter-menu-trigger')) return 'menu'
  if (element.classList.contains('cm-test-gutter-aggregate')) return 'aggregate'
  return 'button'
}

/**
 * Describe a gutter control by its line and control kind. This works for a
 * detached element too, which lets menu dismissal find the replacement after
 * an owner update has rebuilt the marker.
 */
export function describeTestGutterControl(
  element: HTMLElement,
): { line: number; control: TestGutterFocusControl } | null {
  const marker = element.closest('.cm-test-gutter-marker')
  if (!(marker instanceof HTMLElement)) return null
  const raw = marker.getAttribute('data-test-line')
  const line = raw === null ? Number.NaN : Number(raw)
  if (!Number.isInteger(line) || line <= 0) return null
  return { line, control: gutterFocusControl(element) }
}

/**
 * Capture focus only when it is on one of our controls. Background editor
 * focus, dialogs and menu items are intentionally left alone.
 */
export function captureTestMarkerFocus(
  view: EditorView,
): TestMarkerFocus | null {
  const active = view.dom.ownerDocument.activeElement
  if (!(active instanceof HTMLElement) || !view.dom.contains(active)) {
    return null
  }
  if (active.closest('.cm-test-gutter-marker')) {
    const described = describeTestGutterControl(active)
    return described ? { area: 'gutter', ...described } : null
  }
  if (active.closest('.cm-test-failure-chip')) {
    const label = active.getAttribute('aria-label')
    if (label) {
      const widget = active.closest('.cm-test-failure-widget')
      const raw = widget?.getAttribute('data-test-line') ?? null
      const parsed = raw === null ? null : Number(raw)
      return {
        area: 'failure',
        label,
        line: parsed !== null && Number.isInteger(parsed) ? parsed : null,
      }
    }
  }
  return null
}

function findGutterFocusTarget(
  view: EditorView,
  line: number,
  control: TestGutterFocusControl,
): HTMLElement | null {
  const markers = Array.from(
    view.dom.querySelectorAll<HTMLElement>('.cm-test-gutter-marker'),
  )
  const marker = markers.find(
    (candidate) => candidate.dataset.testLine === String(line),
  )
  if (!marker) return null
  const selectors =
    control === 'run'
      ? ['.cm-test-gutter-run', '.cm-test-gutter-button']
      : control === 'menu'
        ? [
            '.cm-test-gutter-menu-trigger',
            '.cm-test-gutter-aggregate',
            '.cm-test-gutter-button',
          ]
        : control === 'aggregate'
          ? ['.cm-test-gutter-aggregate', '.cm-test-gutter-button']
          : ['.cm-test-gutter-button']
  for (const selector of selectors) {
    const target = marker.querySelector<HTMLElement>(selector)
    if (target) return target
  }
  return null
}

/**
 * Restore focus to the rebuilt replacement, or deliberately to the editor when
 * the control no longer exists. This keeps owner/status updates from dropping
 * keyboard focus to <body>.
 */
export function restoreTestMarkerFocus(
  view: EditorView,
  focus: TestMarkerFocus,
): void {
  if (focus.area === 'gutter') {
    const target = findGutterFocusTarget(view, focus.line, focus.control)
    if (target) {
      target.focus()
      return
    }
    view.focus()
    return
  }
  const chips = Array.from(
    view.dom.querySelectorAll<HTMLElement>('.cm-test-failure-chip'),
  )
  const chip = chips.find((candidate) => {
    if (candidate.getAttribute('aria-label') !== focus.label) return false
    if (focus.line === null) return true
    const widget = candidate.closest('.cm-test-failure-widget')
    return widget?.getAttribute('data-test-line') === String(focus.line)
  })
  if (chip) {
    chip.focus()
    return
  }
  view.focus()
}

const testGutterAccessibility = ViewPlugin.define((view) => {
  syncTestGutterAccessibility(view)
  return {
    update(update) {
      syncTestGutterAccessibility(update.view)
    },
  }
})

/**
 * The test-only CodeMirror extension. It is installed through a Compartment so
 * catalog/result updates reconfigure the extension without recreating the
 * editor (selection and undo history survive). Decorations are line-addressed
 * from the catalog: they stay at their recorded line number until a Refresh
 * replaces the catalog rather than being position-mapped through edits. No
 * LSP is involved.
 */
export function createTestDecorationExtension(
  decorations: TestEditorDecoration[],
  callbacks: TestDecorationCallbacks,
): Extension {
  const groups = groupTestDecorationsByLine(decorations)
  if (groups.length === 0) return testGutterAccessibility

  const hasActions = groups.some((group) => menuEligible(group))
  const extension: Extension = [
    testGutterAccessibility,
    Prec.high(
      gutter({
        class: `cm-test-gutter${hasActions ? ' has-actions' : ''}`,
        markers: (view) =>
          buildGutterMarkers(view, groups, callbacks),
        domEventHandlers: {
          contextmenu(view, line, event) {
            const lineNumber = view.state.doc.lineAt(line.from).number
            const group = groupForLine(groups, lineNumber)
            if (!group) return false
            const mouse = event as MouseEvent
            event.preventDefault()
            callbacks.openMenu({
              items: group.items,
              line: lineNumber,
              anchor: {
                x: typeof mouse.clientX === 'number' ? mouse.clientX : 0,
                y:
                  (typeof mouse.clientY === 'number'
                    ? mouse.clientY
                    : 0) + 4,
              },
              returnFocus: view.contentDOM,
            })
            return true
          },
        },
      }),
    ),
    EditorView.decorations.compute(['doc'], (state) => {
      // A lightweight stand-in view is not needed for line addressing: use
      // the state's document to map fixed line numbers to positions.
      return buildLineDecorationsFromState(state.doc, groups, callbacks)
    }),
    EditorView.domEventHandlers({
      contextmenu(event, view) {
        const at = lineAtEvent(view, event)
        if (!at) return false
        const group = groupForLine(groups, at.line)
        if (!group) return false
        event.preventDefault()
        callbacks.openMenu({
          items: group.items,
          line: at.line,
          anchor: at.anchor,
          returnFocus: view.contentDOM,
        })
        return true
      },
    }),
    keymap.of([
      {
        key: 'Shift-F10',
        run: (view) => {
          const line = view.state.doc.lineAt(view.state.selection.main.head)
          const group = groupForLine(groups, line.number)
          if (!group) return false
          const coords = view.coordsAtPos(view.state.selection.main.head)
          callbacks.openMenu({
            items: group.items,
            line: line.number,
            anchor: {
              x: coords?.left ?? 0,
              y: (coords?.bottom ?? 0) + 4,
            },
            returnFocus: view.contentDOM,
          })
          return true
        },
      },
    ]),
  ]
  return extension
}

function buildLineDecorationsFromState(
  doc: Text,
  groups: TestDecorationGroup[],
  callbacks: TestDecorationCallbacks,
): DecorationSet {
  const decorations = []
  for (const group of groups) {
    if (group.line > doc.lines) continue
    const line = doc.line(group.line)
    const failureItems = group.items.filter(
      (item) => item.status === 'failed' || item.status === 'errored',
    )
    if (failureItems.length === 0) continue
    decorations.push(
      Decoration.line({ class: 'cm-test-failed-line' }).range(line.from),
    )
    decorations.push(
      Decoration.widget({
        widget: new TestFailureWidget(failureItems, group.line, callbacks),
        side: 1,
      }).range(line.to),
    )
  }
  return Decoration.set(decorations, true)
}
