import { readFileSync } from 'node:fs'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  agentProfile,
  memoryEntries,
  memoryImportBatches,
  memoryOverview,
  memoryProposals,
  memorySearch,
  memorySettings,
  sessionSearch,
  setMemorySettings,
  pickSkillRoot,
  skillReload,
  skillsOverview,
  skillsSetMaster,
  skillRootsUpdate,
} from '../api'
import type {
  MemoryOverview,
  SkillCandidate,
  SkillRootRecord,
  SkillsOverview,
} from '../types'
import { SkillsMemoryDialog } from './SkillsMemoryDialog'

vi.mock('../api', () => ({
  skillsOverview: vi.fn(),
  skillsSetMaster: vi.fn(),
  skillDetail: vi.fn(),
  skillPreview: vi.fn(),
  skillSetEnabled: vi.fn(),
  skillReload: vi.fn(),
  skillImportPreview: vi.fn(),
  skillImport: vi.fn(),
  skillExport: vi.fn(),
  skillCreate: vi.fn(),
  skillUpdate: vi.fn(),
  skillDelete: vi.fn(),
  skillRoots: vi.fn(),
  skillRootsUpdate: vi.fn(),
  skillTrustCurrent: vi.fn(),
  skillReveal: vi.fn(),
  pickSkillImportSource: vi.fn(),
  pickSkillExportDestination: vi.fn(),
  pickSkillRoot: vi.fn(),
  agentProfile: vi.fn(),
  setAgentProfile: vi.fn(),
  memoryEntries: vi.fn(),
  memorySearch: vi.fn(),
  memoryOverview: vi.fn(),
  memoryCreate: vi.fn(),
  memoryUpdate: vi.fn(),
  memoryDelete: vi.fn(),
  memorySetPinned: vi.fn(),
  memoryProposals: vi.fn(),
  memoryReview: vi.fn(),
  memoryClear: vi.fn(),
  memoryExport: vi.fn(),
  memoryImportPreview: vi.fn(),
  memoryImport: vi.fn(),
  memoryImportBatches: vi.fn(),
  memoryImportUndo: vi.fn(),
  pickMemoryImportSource: vi.fn(),
  pickMemoryExportDestination: vi.fn(),
  memorySettings: vi.fn(),
  setMemorySettings: vi.fn(),
  sessionSearch: vi.fn(),
  sessionRead: vi.fn(),
}))

const mockOverview = vi.mocked(skillsOverview)
const mockSetMaster = vi.mocked(skillsSetMaster)
const mockReload = vi.mocked(skillReload)
const mockRootsUpdate = vi.mocked(skillRootsUpdate)
const mockPickRoot = vi.mocked(pickSkillRoot)
const mockAgentProfile = vi.mocked(agentProfile)
const mockMemoryEntries = vi.mocked(memoryEntries)
const mockMemorySearch = vi.mocked(memorySearch)
const mockMemoryOverview = vi.mocked(memoryOverview)
const mockMemoryProposals = vi.mocked(memoryProposals)
const mockMemoryImportBatches = vi.mocked(memoryImportBatches)
const mockMemorySettings = vi.mocked(memorySettings)
const mockSetMemorySettings = vi.mocked(setMemorySettings)
const mockSessionSearch = vi.mocked(sessionSearch)

const PROJECT_ROOT = '/projects/demo'

const STYLES = readFileSync('src/styles.css', 'utf8')
const AA_TEXT_CONTRAST = 4.5

type Rgba = { r: number; g: number; b: number; a: number }
type CssRule = { selectors: string[]; body: string }
type ThemeName = 'dark' | 'light' | 'contrast'
const THEMES: ThemeName[] = ['dark', 'light', 'contrast']

function stripCssComments(css: string): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, '')
}

// Extract top-level CSS rules. At-rule blocks (media, supports, keyframes,
// theme) are returned as a single rule with their nested body intact; callers
// that need the nested rules parse that body again.
function topLevelRules(css: string): CssRule[] {
  const rules: CssRule[] = []
  let cursor = 0
  while (cursor < css.length) {
    const open = css.indexOf('{', cursor)
    if (open < 0) break
    const prelude =
      css
        .slice(cursor, open)
        .split(/[;}]/)
        .pop()
        ?.trim() ?? ''
    let depth = 1
    let close = open + 1
    while (close < css.length && depth > 0) {
      if (css[close] === '{') depth += 1
      else if (css[close] === '}') depth -= 1
      close += 1
    }
    rules.push({
      selectors: prelude.split(',').map((selector) => selector.trim()),
      body: css.slice(open + 1, close - 1),
    })
    cursor = close
  }
  return rules
}

function parseDeclarations(body: string): Record<string, string> {
  const declarations: Record<string, string> = {}
  let parens = 0
  let start = 0
  const parts: string[] = []
  for (let index = 0; index < body.length; index += 1) {
    const character = body[index]
    if (character === '(') parens += 1
    else if (character === ')') parens -= 1
    else if (character === ';' && parens === 0) {
      parts.push(body.slice(start, index))
      start = index + 1
    }
  }
  parts.push(body.slice(start))
  for (const part of parts) {
    const colon = part.indexOf(':')
    if (colon < 0) continue
    const name = part.slice(0, colon).trim()
    if (!name) continue
    declarations[name] = part.slice(colon + 1).trim()
  }
  return declarations
}

const CSS_RULES = topLevelRules(stripCssComments(STYLES))

function themeBlockOverrides(theme: ThemeName): Record<string, string> {
  if (theme === 'dark') return {}
  const selector = `:root[data-theme="${theme}"]`
  const blocks = CSS_RULES.filter((rule) =>
    rule.selectors.includes(selector),
  )
  if (blocks.length === 0) {
    throw new Error(`Missing ${selector} block in src/styles.css`)
  }
  const overrides: Record<string, string> = {}
  for (const block of blocks) {
    Object.assign(overrides, parseDeclarations(block.body))
  }
  return overrides
}

function tokensFor(theme: ThemeName): Record<string, string> {
  const tokens: Record<string, string> = {}
  for (const rule of CSS_RULES) {
    if (rule.selectors.includes(':root')) {
      Object.assign(tokens, parseDeclarations(rule.body))
    }
  }
  Object.assign(tokens, themeBlockOverrides(theme))
  return tokens
}

// Find the winning declaration for a selector in a theme: a theme-qualified
// rule wins over the base rule, otherwise the last matching declaration in
// source order wins.
function cssValue(
  theme: ThemeName,
  selector: string,
  property: string,
): string {
  let base: string | undefined
  let themed: string | undefined
  for (const rule of CSS_RULES) {
    const declarations = parseDeclarations(rule.body)
    if (!(property in declarations)) continue
    if (rule.selectors.includes(selector)) base = declarations[property]
    if (
      theme !== 'dark' &&
      rule.selectors.includes(`:root[data-theme="${theme}"] ${selector}`)
    ) {
      themed = declarations[property]
    }
  }
  const value = themed ?? base
  if (value === undefined) {
    throw new Error(
      `No ${property} declaration for ${selector} in the ${theme} theme`,
    )
  }
  return value
}

function resolveValue(
  value: string,
  tokens: Record<string, string>,
  depth = 0,
): string {
  if (depth > 20) {
    throw new Error(`var() resolution exceeded depth for ${value}`)
  }
  const start = value.indexOf('var(')
  if (start < 0) return value.trim()
  let parens = 1
  let end = -1
  for (let index = start + 4; index < value.length; index += 1) {
    if (value[index] === '(') parens += 1
    else if (value[index] === ')') {
      parens -= 1
      if (parens === 0) {
        end = index
        break
      }
    }
  }
  if (end < 0) throw new Error(`Unterminated var() in ${value}`)
  const inner = value.slice(start + 4, end)
  const comma = inner.indexOf(',')
  const name = (comma >= 0 ? inner.slice(0, comma) : inner).trim()
  const fallback = comma >= 0 ? inner.slice(comma + 1).trim() : undefined
  const replacement = tokens[name] ?? fallback
  if (replacement === undefined) throw new Error(`Missing theme token ${name}`)
  const resolved = resolveValue(replacement, tokens, depth + 1)
  return resolveValue(
    `${value.slice(0, start)}${resolved}${value.slice(end + 1)}`,
    tokens,
    depth + 1,
  )
}

function parseColor(value: string, label: string): Rgba {
  const trimmed = value.trim().toLowerCase()
  if (trimmed === 'transparent') return { r: 0, g: 0, b: 0, a: 0 }
  const hex = /^#([0-9a-f]{3,8})$/.exec(trimmed)
  if (hex) {
    let digits = hex[1]
    if (digits.length === 3 || digits.length === 4) {
      digits = digits
        .split('')
        .map((digit) => `${digit}${digit}`)
        .join('')
    }
    if (digits.length !== 6 && digits.length !== 8) {
      throw new Error(`${label}: unsupported hex colour ${value}`)
    }
    return {
      r: Number.parseInt(digits.slice(0, 2), 16),
      g: Number.parseInt(digits.slice(2, 4), 16),
      b: Number.parseInt(digits.slice(4, 6), 16),
      a:
        digits.length === 8
          ? Number.parseInt(digits.slice(6, 8), 16) / 255
          : 1,
    }
  }
  const fade =
    /^color-mix\(in srgb, (.+) ([\d.]+)%, transparent\)$/.exec(trimmed)
  if (fade) {
    const base = parseColor(fade[1], label)
    return { ...base, a: base.a * (Number.parseFloat(fade[2]) / 100) }
  }
  const rgb = /^rgba?\(([^)]+)\)$/.exec(trimmed)
  if (!rgb) throw new Error(`${label}: unsupported colour ${value}`)
  const parts = rgb[1].split(/[,\s/]+/).filter(Boolean)
  if (parts.length < 3 || parts.length > 4) {
    throw new Error(`${label}: expected 3 or 4 channels in ${value}`)
  }
  const channel = (part: string): number =>
    part.endsWith('%')
      ? (Number.parseFloat(part) / 100) * 255
      : Number.parseFloat(part)
  const alphaPart = parts[3]
  const alpha = alphaPart
    ? alphaPart.endsWith('%')
      ? Number.parseFloat(alphaPart) / 100
      : Number.parseFloat(alphaPart)
    : 1
  return {
    r: channel(parts[0]),
    g: channel(parts[1]),
    b: channel(parts[2]),
    a: alpha,
  }
}

function composite(foreground: Rgba, background: Rgba): Rgba {
  const alpha = foreground.a + background.a * (1 - foreground.a)
  if (alpha === 0) return { r: 0, g: 0, b: 0, a: 0 }
  return {
    r:
      (foreground.r * foreground.a +
        background.r * background.a * (1 - foreground.a)) /
      alpha,
    g:
      (foreground.g * foreground.a +
        background.g * background.a * (1 - foreground.a)) /
      alpha,
    b:
      (foreground.b * foreground.a +
        background.b * background.a * (1 - foreground.a)) /
      alpha,
    a: alpha,
  }
}

function relativeLuminance(color: Rgba): number {
  const channel = (value: number): number => {
    const normalized = value / 255
    return normalized <= 0.03928
      ? normalized / 12.92
      : ((normalized + 0.055) / 1.055) ** 2.4
  }
  return (
    0.2126 * channel(color.r) +
    0.7152 * channel(color.g) +
    0.0722 * channel(color.b)
  )
}

function contrastRatio(foreground: Rgba, background: Rgba): number {
  if (Math.abs(background.a - 1) > 1e-6) {
    throw new Error('contrast background must be opaque')
  }
  const solidForeground =
    foreground.a < 1 ? composite(foreground, background) : foreground
  const first = relativeLuminance(solidForeground)
  const second = relativeLuminance(background)
  const lighter = Math.max(first, second)
  const darker = Math.min(first, second)
  return (lighter + 0.05) / (darker + 0.05)
}

// The Skills dialog emits normal-size text, so WCAG AA requires 4.5:1 for
// every pair. The initial Skills-tab state emits no placeholder text; disabled
// button text is included through the dialog-scoped disabled opacity. Memory,
// History and settings reuse these same dialog tokens with no new colour
// values.
function skillsDialogContrastPairs(theme: ThemeName) {
  const tokens = tokensFor(theme)
  const tokenColor = (name: string): Rgba =>
    parseColor(resolveValue(`var(${name})`, tokens), `${theme} ${name}`)
  const cssColor = (selector: string, property = 'color'): Rgba =>
    parseColor(
      resolveValue(cssValue(theme, selector, property), tokens),
      `${theme} ${selector} ${property}`,
    )
  const backdrop = tokenColor('--background')
  if (Math.abs(backdrop.a - 1) > 1e-6) {
    throw new Error(`${theme} --background must be opaque`)
  }
  const surface = (selector: string, underneath: Rgba): Rgba => {
    const resolved = composite(cssColor(selector, 'background'), underneath)
    if (Math.abs(resolved.a - 1) > 1e-6) {
      throw new Error(
        `${theme} ${selector} did not resolve to an opaque surface`,
      )
    }
    return resolved
  }

  const dialog = surface('.palette', backdrop)
  const panel = surface('.skills-section', dialog)
  const raised = surface('.skills-candidate', panel)
  const code = surface('.skills-skillmd', panel)
  const historyMessage = surface('.session-history-message', panel)
  const textarea = surface('.ai-field textarea', panel)
  const fieldInput = surface('.ai-field input', panel)
  const fieldSelect = surface('.ai-field select', panel)
  const primaryPanel = surface('.ai-primary-button', panel)
  const warningPanel = surface('.ai-warning', panel)
  const warningDialog = surface('.ai-warning', dialog)
  const skillsWarnings = surface('.skills-warnings', dialog)
  const errorSummary = surface('.skills-error-summary', dialog)

  const textPairs: Array<{
    label: string
    selector: string
    background: Rgba
  }> = [
    { label: 'dialog text', selector: '.palette', background: dialog },
    {
      label: 'inherited text on a section panel',
      selector: '.palette',
      background: panel,
    },
    {
      label: 'inherited text on a candidate/root',
      selector: '.palette',
      background: raised,
    },
    {
      label: 'keymap description',
      selector: '.keymap-description',
      background: dialog,
    },
    { label: 'close button', selector: '.palette-close', background: dialog },
    {
      label: 'manager heading',
      selector: '.skills-manager-heading',
      background: dialog,
    },
    { label: 'operation log', selector: '.skills-log-list', background: dialog },
    { label: 'success status', selector: '.ai-success', background: dialog },
    {
      label: 'skills warnings body',
      selector: '.skills-warnings',
      background: skillsWarnings,
    },
    {
      label: 'skills warnings emphasis',
      selector: '.skills-warnings strong',
      background: skillsWarnings,
    },
    {
      label: 'error summary',
      selector: '.skills-error-summary',
      background: errorSummary,
    },
    {
      label: 'section heading',
      selector: '.skills-section h3',
      background: panel,
    },
    {
      label: 'subsection heading',
      selector: '.skills-subsection h4',
      background: panel,
    },
    { label: 'muted text on dialog', selector: '.ai-muted', background: dialog },
    { label: 'muted text on panel', selector: '.ai-muted', background: panel },
    {
      label: 'muted text on candidate/root',
      selector: '.ai-muted',
      background: raised,
    },
    { label: 'checkbox/radio label', selector: '.ai-check', background: panel },
    { label: 'field label on panel', selector: '.ai-field', background: panel },
    {
      label: 'field input text on panel',
      selector: '.ai-field input',
      background: fieldInput,
    },
    {
      label: 'field select text on panel',
      selector: '.ai-field select',
      background: fieldSelect,
    },
    {
      label: 'fieldset legend',
      selector: '.skills-destination legend',
      background: panel,
    },
    {
      label: 'meta label on panel',
      selector: '.skills-meta dt',
      background: panel,
    },
    {
      label: 'meta label on candidate',
      selector: '.skills-meta dt',
      background: raised,
    },
    {
      label: 'meta value on panel',
      selector: '.skills-meta dd',
      background: panel,
    },
    {
      label: 'meta value on candidate',
      selector: '.skills-meta dd',
      background: raised,
    },
    {
      label: 'memory content preview on candidate',
      selector: '.memory-content-preview',
      background: raised,
    },
    {
      label: 'session history snippet on candidate',
      selector: '.session-history-snippet',
      background: raised,
    },
    {
      label: 'session history message text',
      selector: '.session-history-message',
      background: historyMessage,
    },
    {
      label: 'candidate heading',
      selector: '.skills-candidate-head h4',
      background: raised,
    },
    { label: 'root heading', selector: '.skills-root h4', background: raised },
    {
      label: 'master switch label',
      selector: '.skills-master label',
      background: panel,
    },
    { label: 'badge text', selector: '.skills-badge', background: raised },
    {
      label: 'danger badge',
      selector: '.skills-badge.is-danger',
      background: raised,
    },
    {
      label: 'findings on panel',
      selector: '.skills-findings',
      background: panel,
    },
    {
      label: 'findings on candidate',
      selector: '.skills-findings',
      background: raised,
    },
    {
      label: 'finding error on panel',
      selector: '.skills-finding.is-error',
      background: panel,
    },
    {
      label: 'finding error on candidate',
      selector: '.skills-finding.is-error',
      background: raised,
    },
    {
      label: 'finding warning on panel',
      selector: '.skills-finding.is-warning',
      background: panel,
    },
    {
      label: 'finding warning on candidate',
      selector: '.skills-finding.is-warning',
      background: raised,
    },
    {
      label: 'finding info on panel',
      selector: '.skills-finding.is-info',
      background: panel,
    },
    {
      label: 'finding info on candidate',
      selector: '.skills-finding.is-info',
      background: raised,
    },
    {
      label: 'risk indicators on panel',
      selector: '.skills-risks',
      background: panel,
    },
    {
      label: 'risk indicators on candidate',
      selector: '.skills-risks',
      background: raised,
    },
    {
      label: 'resource tree on panel',
      selector: '.skills-resource-tree',
      background: panel,
    },
    {
      label: 'resource tree on candidate',
      selector: '.skills-resource-tree',
      background: raised,
    },
    {
      label: 'manifest summary',
      selector: '.skills-manifest summary',
      background: panel,
    },
    { label: 'inline error', selector: '.ai-error', background: panel },
    {
      label: 'inline warning on panel',
      selector: '.ai-warning',
      background: warningPanel,
    },
    {
      label: 'inline warning on dialog',
      selector: '.ai-warning',
      background: warningDialog,
    },
    { label: 'tab label', selector: '.code-tab', background: panel },
    {
      label: 'active tab label',
      selector: '.code-tab.is-active',
      background: panel,
    },
    { label: 'SKILL.md text', selector: '.skills-skillmd', background: code },
    {
      label: 'editor textarea text',
      selector: '.ai-field textarea',
      background: textarea,
    },
    {
      label: 'disabled editor textarea text',
      selector: '.skills-memory-dialog .skills-editor-textarea:disabled',
      background: textarea,
    },
    {
      label: 'small button on dialog',
      selector: '.ai-small-button',
      background: dialog,
    },
    {
      label: 'small button on panel',
      selector: '.ai-small-button',
      background: panel,
    },
    {
      label: 'small button on candidate/root',
      selector: '.ai-small-button',
      background: raised,
    },
    {
      label: 'danger small button on panel',
      selector: '.ai-small-button.is-danger',
      background: panel,
    },
    {
      label: 'danger small button on candidate/root',
      selector: '.ai-small-button.is-danger',
      background: raised,
    },
    {
      label: 'primary button',
      selector: '.ai-primary-button',
      background: primaryPanel,
    },
  ]

  const pairs = textPairs.map(({ label, selector, background }) => ({
    label,
    foreground: cssColor(selector),
    background,
  }))

  const smallDisabledOpacity = Number.parseFloat(
    resolveValue(
      cssValue(
        theme,
        '.skills-memory-dialog .ai-small-button:disabled',
        'opacity',
      ),
      tokens,
    ),
  )
  const primaryDisabledOpacity = Number.parseFloat(
    resolveValue(
      cssValue(
        theme,
        '.skills-memory-dialog .ai-primary-button:disabled',
        'opacity',
      ),
      tokens,
    ),
  )
  if (
    !Number.isFinite(smallDisabledOpacity) ||
    !Number.isFinite(primaryDisabledOpacity)
  ) {
    throw new Error(`${theme} has a non-numeric disabled opacity`)
  }

  const addDisabledSmall = (
    label: string,
    selector: string,
    background: Rgba,
  ) => {
    const color = cssColor(selector)
    pairs.push({
      label,
      foreground: composite(
        { ...color, a: color.a * smallDisabledOpacity },
        background,
      ),
      background,
    })
  }
  addDisabledSmall(
    'disabled small button on panel',
    '.ai-small-button',
    panel,
  )
  addDisabledSmall(
    'disabled small button on candidate/root',
    '.ai-small-button',
    raised,
  )
  addDisabledSmall(
    'disabled danger small button on panel',
    '.ai-small-button.is-danger',
    panel,
  )
  addDisabledSmall(
    'disabled danger small button on candidate/root',
    '.ai-small-button.is-danger',
    raised,
  )

  // Disabled primary buttons are a group: the translucent primary background
  // and the text are rendered together, then the whole group is faded over
  // the enclosing panel surface.
  const primaryText = cssColor('.ai-primary-button')
  pairs.push({
    label: 'disabled primary button',
    foreground: composite(
      { ...primaryText, a: primaryText.a * primaryDisabledOpacity },
      panel,
    ),
    background: composite(
      { ...primaryPanel, a: primaryDisabledOpacity },
      panel,
    ),
  })

  return pairs
}

function emptyRisks() {
  return {
    scripts: [],
    externalUrls: [],
    commands: [],
    toolReferences: [],
    unknownExtensions: [],
    invocationRestrictions: [],
    allowedTools: [],
    secretFindingCount: 0,
    binaryAssets: 0,
  }
}

function candidate(overrides: Partial<SkillCandidate> = {}): SkillCandidate {
  return {
    key: 'user-alpha',
    name: 'Alpha',
    description: 'Alpha description',
    scope: 'user_native',
    source: 'User skills',
    rootId: 'user-native',
    relativePath: 'alpha',
    baseDirectory: '/data/skills/alpha',
    status: 'disabled',
    winner: false,
    enabled: false,
    trusted: false,
    pinned: false,
    hardFailure: false,
    secretFindings: false,
    needsReview: false,
    specValid: true,
    loadable: true,
    readOnly: false,
    editable: true,
    deletable: true,
    modelExposed: false,
    userSelectable: false,
    deliveryLimitExceeded: false,
    shadowed: false,
    shadowedByKey: null,
    manifestDigest: 'a'.repeat(64),
    bodyDigest: 'b'.repeat(64),
    license: 'MIT',
    compatibility: null,
    invocation: {
      modelInvocable: true,
      userInvocable: true,
      restrictions: [],
    },
    risks: emptyRisks(),
    findings: [],
    resources: [
      {
        path: 'SKILL.md',
        name: 'SKILL.md',
        kind: 'text',
        size: 120,
        children: [],
      },
    ],
    resourceCount: 1,
    binaryResourceCount: 0,
    ...overrides,
  }
}

function root(overrides: Partial<SkillRootRecord> = {}): SkillRootRecord {
  return {
    id: 'project-agents',
    scope: 'project',
    projectRoot: PROJECT_ROOT,
    kind: 'project_cross_client',
    label: 'Project .agents skills',
    path: '.agents/skills',
    readOnly: true,
    optional: false,
    available: true,
    skillCount: 1,
    trustedSkillCount: 0,
    error: null,
    ...overrides,
  }
}

function overview(overrides: Partial<SkillsOverview> = {}): SkillsOverview {
  return {
    master: true,
    projectRoot: PROJECT_ROOT,
    roots: [root()],
    rootSuggestions: [],
    candidates: [candidate()],
    modelCatalog: [],
    userChoices: [],
    warnings: [],
    operationLog: [],
    limits: {
      maxCatalogSkills: 64,
      maxCatalogCharacters: 12000,
      maxBodyCharacters: 12000,
      maxEnvelopeCharacters: 20000,
      maxResourceEntries: 200,
    },
    ...overrides,
  }
}

async function expectNoRemainingAxeViolations() {
  const results = await axe.run(document.body, {
    rules: {
      // jsdom has no layout/paint engine, so axe cannot compute painted
      // colours. The region rule is disabled because this self-contained
      // dialog is not wrapped in a landmark container. All other axe rules
      // run; colour contrast is verified separately by the theme-token pair
      // test, which parses the real CSS themes and computes WCAG ratios.
      'color-contrast': { enabled: false },
      region: { enabled: false },
    },
  })
  const messages = results.violations.map(
    (violation) =>
      `${violation.id}: ${violation.help} (${violation.nodes.length} node(s)) ${violation.nodes
        .slice(0, 2)
        .map((node) => node.html)
        .join(' | ')}`,
  )
  expect(messages, messages.join('\n')).toEqual([])
}

function FocusHarness() {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Open skills and memory
      </button>
      <SkillsMemoryDialog
        open={open}
        onOpenChange={setOpen}
        projectRoot={PROJECT_ROOT}
      />
    </>
  )
}

function emptyMemoryOverview(): MemoryOverview {
  return {
    profileChars: 0,
    profileLimitChars: 4000,
    pending: 0,
    pendingLimit: 50,
    global: {
      entries: 0,
      entriesLimit: 2000,
      textBytes: 0,
      textBytesLimit: 8 * 1024 * 1024,
      pinned: 0,
      pinnedChars: 0,
      pinnedCharsLimit: 4000,
      pending: 0,
    },
    project: {
      entries: 0,
      entriesLimit: 1000,
      textBytes: 0,
      textBytesLimit: 4 * 1024 * 1024,
      pinned: 0,
      pinnedChars: 0,
      pinnedCharsLimit: 3000,
      pending: 0,
    },
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockOverview.mockResolvedValue(overview())
  mockSetMaster.mockResolvedValue(overview())
  mockReload.mockResolvedValue(overview())
  mockRootsUpdate.mockResolvedValue(overview())
  mockAgentProfile.mockResolvedValue(null)
  mockMemoryOverview.mockResolvedValue(emptyMemoryOverview())
  mockMemoryEntries.mockResolvedValue([])
  mockMemorySearch.mockResolvedValue([])
  mockMemoryProposals.mockResolvedValue([])
  mockMemoryImportBatches.mockResolvedValue([])
  mockMemorySettings.mockResolvedValue({
    crossProjectRecallEnabled: false,
    crossProjectRecallDefault: false,
    crossProjectRecallSettingKey: 'memory.recall.cross_project.v1',
    crossProjectRecallRequiresExplicitAllProjects: true,
    crossProjectRecallWarning:
      'Agent cross-project session recall is off by default. User History is not gated by this setting.',
    historySearchGated: false,
  })
  mockSetMemorySettings.mockResolvedValue({
    crossProjectRecallEnabled: false,
    crossProjectRecallDefault: false,
    crossProjectRecallSettingKey: 'memory.recall.cross_project.v1',
    crossProjectRecallRequiresExplicitAllProjects: true,
    crossProjectRecallWarning:
      'Agent cross-project session recall is off by default. User History is not gated by this setting.',
    historySearchGated: false,
  })
  mockSessionSearch.mockResolvedValue({ hits: [], redactionCount: 0 })
})

afterEach(() => {
  delete document.documentElement.dataset.theme
})

describe('SkillsMemoryDialog accessibility', () => {
  it('exposes tabs, roving focus and lazy tab panels with Arrow/Home/End keys', async () => {
    const user = userEvent.setup()
    mockOverview.mockResolvedValue(overview())
    render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    const tablist = screen.getByRole('tablist', {
      name: 'Skills and memory sections',
    })
    const skillsTab = within(tablist).getByRole('tab', { name: 'Skills' })
    const memoryTab = within(tablist).getByRole('tab', { name: 'Memory' })
    const historyTab = within(tablist).getByRole('tab', { name: 'History' })
    expect(skillsTab).toHaveAttribute('aria-selected', 'true')
    expect(skillsTab).toHaveAttribute(
      'aria-controls',
      'skills-memory-panel-skills',
    )
    expect(memoryTab).toHaveAttribute(
      'aria-controls',
      'skills-memory-panel-memory',
    )
    expect(historyTab).toHaveAttribute(
      'aria-controls',
      'skills-memory-panel-history',
    )
    skillsTab.focus()
    await user.keyboard('{ArrowRight}')
    expect(memoryTab).toHaveFocus()
    expect(memoryTab).toHaveAttribute('aria-selected', 'true')
    expect(
      screen.getByRole('tabpanel', { name: 'Memory' }),
    ).toHaveAttribute('tabindex', '0')
    await user.keyboard('{End}')
    expect(historyTab).toHaveFocus()
    expect(historyTab).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tabpanel', { name: 'History' })).toBeInTheDocument()
    await user.keyboard('{Home}')
    expect(skillsTab).toHaveFocus()
    expect(skillsTab).toHaveAttribute('aria-selected', 'true')
    expect(
      screen.getByRole('tabpanel', { name: 'Skills' }),
    ).toBeInTheDocument()
  })

  it('keeps focus inside the dialog and returns it to the opener on close', async () => {
    const user = userEvent.setup()
    render(<FocusHarness />)
    const opener = screen.getByRole('button', {
      name: 'Open skills and memory',
    })
    await user.click(opener)
    const dialog = await screen.findByRole('dialog', {
      name: 'Skills & memory',
    })
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    await waitFor(() =>
      expect(dialog.contains(document.activeElement)).toBe(true),
    )
    for (let index = 0; index < 12; index += 1) {
      await user.tab()
      expect(dialog.contains(document.activeElement)).toBe(true)
    }
    await user.click(
      within(dialog).getByRole('button', { name: 'Close skills and memory' }),
    )
    await waitFor(() => expect(opener).toHaveFocus())
    expect(
      screen.queryByRole('dialog', { name: 'Skills & memory' }),
    ).toBeNull()
  })

  it.each(['dark', 'light', 'contrast'])(
    'has no axe violations with color-contrast and region disabled in the %s theme',
    async (theme) => {
      // These runs disable color-contrast and region (see the helper); all
      // remaining axe rules run. The theme-token contrast test below is the
      // colour verification.
      document.documentElement.dataset.theme = theme
      mockOverview.mockResolvedValue(
        overview({
          candidates: [candidate()],
          modelCatalog: [
            {
              key: 'user-alpha',
              name: 'Alpha',
              description: 'Alpha description',
              scope: 'user_native',
              descriptionTruncated: false,
            },
          ],
          userChoices: [
            { key: 'user-alpha', name: 'Alpha', scope: 'user_native' },
          ],
          operationLog: [
            {
              atMs: 1_700_000_000_000,
              action: 'skill_reload',
              outcome: 'ok',
              summary: 'Reloaded 1 skill',
              key: 'user-alpha',
            },
          ],
        }),
      )
      render(
        <SkillsMemoryDialog
          open
          onOpenChange={() => undefined}
          projectRoot={PROJECT_ROOT}
        />,
      )
      await screen.findByRole('checkbox', { name: 'Agent skills' })
      await screen.findByRole('article', { name: /Alpha/ })
      await expectNoRemainingAxeViolations()
    },
  )

  it('has no axe violations on the populated Memory tab outside color contrast', async () => {
    const user = userEvent.setup()
    const timestamp = 1_700_000_000_000
    mockAgentProfile.mockResolvedValue({
      content: 'Prefers concise answers.',
      contentHash: 'a'.repeat(64),
      updatedAtMs: timestamp,
    })
    mockMemoryOverview.mockResolvedValue({
      ...emptyMemoryOverview(),
      profileChars: 24,
      pending: 1,
      global: {
        entries: 1,
        entriesLimit: 2000,
        textBytes: 64,
        textBytesLimit: 8 * 1024 * 1024,
        pinned: 1,
        pinnedChars: 23,
        pinnedCharsLimit: 4000,
        pending: 1,
      },
    })
    mockMemoryEntries.mockResolvedValue([
      {
        id: 'memory-1',
        scope: 'global',
        projectRoot: null,
        category: 'preference',
        title: 'Preferred answer style',
        content: 'Prefer concise answers.',
        tags: ['style'],
        pinned: true,
        origin: 'user',
        sourceSessionId: 'session-1',
        sourceLabel: 'Earlier session',
        contentHash: 'b'.repeat(64),
        importBatchId: null,
        createdAtMs: timestamp,
        updatedAtMs: timestamp,
        lastUsedAtMs: timestamp,
        sourceSessionAvailable: true,
        redacted: false,
      },
    ])
    mockMemoryProposals.mockResolvedValue([
      {
        id: 'proposal-1',
        action: 'add',
        targetId: null,
        baseHash: null,
        scope: 'global',
        projectRoot: null,
        category: 'preference',
        title: 'Proposed preference',
        content: 'Proposed content.',
        tags: ['proposal'],
        pinned: false,
        origin: 'agent',
        sourceSessionId: 'session-1',
        sourceLabel: 'Agent session',
        createdAtMs: timestamp,
        expiresAtMs: timestamp + 30 * 24 * 60 * 60 * 1000,
      },
    ])
    mockMemoryImportBatches.mockResolvedValue([
      {
        id: 'batch-1',
        sourceFormat: 'elucid.agent-memory',
        sourceVersion: 1,
        sourceDigest: 'c'.repeat(64),
        sourceLabel: 'memory.json',
        targetMapping: {
          projectMapping: 'global',
          globalEntries: 1,
          projectEntries: 0,
          sourceProject: null,
        },
        sourceProject: null,
        importedAtMs: timestamp,
        expiresAtMs: timestamp + 90 * 24 * 60 * 60 * 1000,
        status: 'applied',
        profileReplaced: false,
        profileRestoreAvailable: false,
        profilePreviousPresent: false,
        pinsApplied: false,
        entryCount: 1,
      },
    ])
    render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    await user.click(screen.getByRole('tab', { name: 'Memory' }))
    const profile = await screen.findByRole('textbox', {
      name: 'Global profile',
    })
    await waitFor(() => expect(profile).not.toBeDisabled())
    await screen.findByRole('article', {
      name: /Preferred answer style/,
    })
    await expectNoRemainingAxeViolations()
  })

  it('has no axe violations on the built-in History tab outside color contrast', async () => {
    const user = userEvent.setup()
    render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    await user.click(screen.getByRole('tab', { name: 'History' }))
    await screen.findByRole('heading', { name: 'Session history' })
    await screen.findByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
    await expectNoRemainingAxeViolations()
  })

  // jsdom cannot paint, so axe's color-contrast rule is disabled above. This
  // parses the actual theme custom-property blocks in src/styles.css, resolves
  // var() and composites translucent surfaces, then computes WCAG contrast for
  // every text/background pair the Skills dialog emits. It also asserts that
  // the light/contrast themes really override the dark defaults, so a parser
  // bug cannot silently reuse one palette for all three themes.
  it.each(THEMES)(
    'meets WCAG AA contrast for the Skills dialog in the %s theme',
    (theme) => {
      const overrides = themeBlockOverrides(theme)
      const tokens = tokensFor(theme)
      if (theme !== 'dark') {
        expect(Object.keys(overrides).length).toBeGreaterThan(0)
        for (const token of [
          '--panel',
          '--foreground',
          '--ink-danger',
          '--primary',
        ]) {
          expect(
            overrides[token],
            `${theme} block should override ${token}`,
          ).toBeDefined()
        }
        const darkTokens = tokensFor('dark')
        expect(tokens['--panel']).not.toBe(darkTokens['--panel'])
        expect(tokens['--foreground']).not.toBe(darkTokens['--foreground'])
      }

      const pairs = skillsDialogContrastPairs(theme)
      const failures = pairs
        .map((pair) => ({
          ...pair,
          ratio: contrastRatio(pair.foreground, pair.background),
        }))
        .filter((pair) => pair.ratio < AA_TEXT_CONTRAST)
      expect(
        failures.map(
          (failure) => `${failure.label}: ${failure.ratio.toFixed(2)}:1`,
        ),
        `${theme} theme text/background pairs below WCAG AA (${AA_TEXT_CONTRAST}:1)`,
      ).toEqual([])
      expect(pairs.length).toBeGreaterThan(40)
    },
  )

  it('has a keyboard path for the master switch and the native root picker token', async () => {
    const user = userEvent.setup()
    render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    const master = screen.getByRole('checkbox', { name: 'Agent skills' })
    master.focus()
    await user.keyboard(' ')
    await waitFor(() => expect(mockSetMaster).toHaveBeenCalledWith(false))

    mockPickRoot.mockResolvedValue({
      token: 'root-token',
      label: '/home/user/.claude/skills',
      purpose: 'skill_root',
      expiresAtMs: Date.now() + 15 * 60 * 1000,
    })
    const addRoot = screen.getByRole('button', { name: 'Add project root…' })
    addRoot.focus()
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(mockRootsUpdate).toHaveBeenCalledWith({
        action: 'add',
        scope: 'project',
        selectionToken: 'root-token',
      }),
    )
    expect(mockPickRoot).toHaveBeenCalledWith('project')
  })

  it('lazily renders large candidate lists and bounded resource branches', async () => {
    const user = userEvent.setup()
    const manyCandidates = Array.from({ length: 15 }, (_, index) =>
      candidate({
        key: `user-skill-${index + 1}`,
        name: `Skill ${index + 1}`,
        relativePath: `skill-${index + 1}`,
      }),
    )
    const bigResources = Array.from({ length: 25 }, (_, index) => ({
      path: `big/file-${String(index + 1).padStart(2, '0')}.txt`,
      name: `file-${String(index + 1).padStart(2, '0')}.txt`,
      kind: 'text' as const,
      size: 10,
      children: [],
    }))
    manyCandidates[0] = candidate({
      key: 'user-skill-1',
      name: 'Skill 1',
      relativePath: 'skill-1',
      resources: [
        {
          path: 'big',
          name: 'big',
          kind: 'directory',
          size: null,
          children: bigResources,
        },
      ],
    })
    mockOverview.mockResolvedValue(overview({ candidates: manyCandidates }))
    render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    expect(screen.queryByText('Skill 13')).toBeNull()
    await user.click(
      screen.getByRole('button', { name: 'Show more skills (3)' }),
    )
    expect(screen.getByText('Skill 13')).toBeInTheDocument()

    const first = screen.getByRole('article', {
      name: 'Skill 1 (user-skill-1)',
    })
    await user.click(within(first).getByRole('button', { name: /big/ }))
    expect(within(first).queryByText('file-21.txt')).toBeNull()
    await user.click(
      within(first).getByRole('button', { name: /Show 5 more resources/ }),
    )
    expect(within(first).getByText('file-21.txt')).toBeInTheDocument()
  })

  it('announces successful actions politely and puts action errors in an alert', async () => {
    const user = userEvent.setup()
    render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    await user.click(screen.getByRole('button', { name: 'Reload skills' }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Reloaded skills from disk/,
      ),
    )
    mockSetMaster.mockRejectedValueOnce(
      new Error('The engine could not change the master switch.'),
    )
    await user.click(screen.getByRole('checkbox', { name: 'Agent skills' }))
    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent(
        /could not change the master switch/,
      ),
    )
  })

  it('keeps interactive targets at least 24px and honors the dialog-specific reduced-motion block', () => {
    expect(STYLES).toMatch(
      /\.skills-memory-dialog button,\s*\n\.skills-memory-dialog summary\s*\{[\s\S]*?min-height:\s*24px/,
    )
    expect(STYLES).toMatch(
      /\.skills-memory-dialog input\[type="checkbox"\],[\s\S]*?\.skills-memory-dialog input\[type="radio"\]\s*\{[\s\S]*?width:\s*24px/,
    )

    // Parse the reduced-motion media blocks instead of letting a regex span
    // from the earlier global `*` block to the dialog. The dialog selectors
    // must be in their own block with explicit animation/transition shutdowns.
    const reducedMotionBlocks = CSS_RULES.filter(
      (rule) =>
        rule.selectors.length === 1 &&
        rule.selectors[0].startsWith('@media') &&
        rule.selectors[0].includes('prefers-reduced-motion: reduce'),
    )
    const dialogRules = reducedMotionBlocks.flatMap((block) =>
      topLevelRules(block.body).filter(
        (rule) =>
          rule.selectors.includes('.skills-memory-dialog') &&
          rule.selectors.includes('.skills-memory-dialog *'),
      ),
    )
    expect(
      dialogRules,
      'expected one dialog-scoped reduced-motion rule',
    ).toHaveLength(1)
    const declarations = parseDeclarations(dialogRules[0].body)
    expect(declarations.animation).toBe('none !important')
    expect(declarations.transition).toBe('none !important')
    expect(declarations['scroll-behavior']).toBe('auto !important')
  })

  it('keeps a polite status region for action feedback', async () => {
    const user = userEvent.setup()
    render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    const status = screen.getByRole('status')
    expect(status).toHaveAttribute('aria-live', 'polite')
    expect(status.textContent).toBe('')
    await user.click(screen.getByRole('button', { name: 'Reload skills' }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Reloaded skills from disk/,
      ),
    )
  })
})
