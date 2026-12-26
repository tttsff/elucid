export type Keymap = Record<string, string>

const STORAGE_KEY = 'engine.keymap.v1'

export const LEADER = 'Space'

export const STANDARD_KEYMAP: Keymap = {
  'palette.open': 'Mod+Shift+P',
  'search.open': 'Mod+K, /, Space f',
  'quickopen.open': 'Mod+P',
  'ai.open': 'Space a',
  'ai.explain.step': 'Space e',
  'help.open': '?',
  'theme.cycle': 'Space t',
  'values.toggle': 'Space v',
  'session.stop': 'Space s',
  'session.start': 'Space r',
  'preview.open': 'Space o',
  'project.focus': 'Space p',
  'index.open': 'Space i',
  'data.open': 'Space d',
  'view.code': 'Space c',
  'view.structure': 'Space u',
  'view.editor': 'Space b',
  'view.agent': 'Space g',
  'view.api': '',
  'view.preview': 'Space w',
  'view.terminal': 'Space m',
  'terminal.toggle': '',
  'terminal.new': '',
  'terminal.search': '',
  'test.show': '',
  'test.runAll': '',
  'test.runFile': '',
  'test.rerunFailed': '',
  'test.stop': '',
  'test.runAtCursor': '',
  'view.zen': 'Space z',
  'view.preview.expand': '',
  'view.collapse.control': '',
  'view.collapse.story': '',
  'view.collapse.code': '',
  'lsp.completion': 'Mod+Space',
  'lsp.nextDiagnostic': 'F8',
  'lsp.symbols': 'Mod+Shift+O',
  'editor.goToLine': 'Mod-G',
  'editor.definition': 'F12',
  'editor.references': 'Shift-F12',
  'editor.multiCursor': 'Alt-/',
  'editor.multiCursorAlternative': 'Alt-i',
}

export const COMMAND_LABELS: Record<string, string> = {
  'palette.open': 'Open command palette',
  'search.open': 'Search the project',
  'quickopen.open': 'Quick Open files',
  'search.mode.hybrid': 'Search with hybrid ranking',
  'search.mode.literal': 'Search literally',
  'search.mode.regex': 'Search with a regular expression',
  'ai.open': 'Open AI explanation',
  'ai.explain.action': 'Explain the selected action',
  'ai.explain.step': 'Explain the selected step',
  'help.open': 'Show keyboard shortcuts',
  'theme.cycle': 'Cycle theme',
  'values.toggle': 'Toggle captured values',
  'session.stop': 'Stop the current session',
  'session.start': 'Start the project',
  'project.open': 'Open the typed project path',
  'preview.open': 'Open the preview in a browser',
  'project.focus': 'Focus the project path',
  'index.open': 'Open the index report',
  'data.open': 'Open data and diagnostics',
  'view.code': 'Show the Code tab',
  'view.structure': 'Show the Structure tab',
  'view.editor': 'Show the Editor tab',
  'view.agent': 'Show the Agent tab',
  'view.api': 'Show the API tab',
  'view.preview': 'Show the Preview tab',
  'view.terminal': 'Show the Commands tab',
  'terminal.toggle': 'Toggle terminal panel',
  'terminal.new': 'New terminal',
  'terminal.search': 'Search terminal',
  'test.show': 'Show Tests',
  'test.runAll': 'Run all tests',
  'test.runFile': 'Run tests in the active file',
  'test.rerunFailed': 'Rerun failed tests',
  'test.stop': 'Stop test runs and watches',
  'test.runAtCursor': 'Run test at cursor',
  'view.zen': 'Toggle zen mode',
  'view.preview.expand': 'Expand the preview',
  'view.collapse.control': 'Toggle Local Control',
  'view.collapse.story': 'Toggle Observed Story',
  'view.collapse.code': 'Toggle Source & Editing',
  'lsp.completion': 'LSP completion',
  'lsp.nextDiagnostic': 'Next LSP diagnostic',
  'lsp.symbols': 'Quick Open LSP symbols',
  'editor.goToLine': 'Go to line',
  'editor.definition': 'Go to definition',
  'editor.references': 'Go to references',
  'editor.multiCursor': 'Multi-cursor completion',
  'editor.multiCursorAlternative': 'Multi-cursor completion alternative',
}

export function isMacPlatform(): boolean {
  const navigatorWithData = navigator as Navigator & {
    userAgentData?: { platform?: string }
  }
  const platform =
    navigatorWithData.userAgentData?.platform ||
    navigator.platform ||
    navigator.userAgent ||
    ''
  return /mac|iphone|ipad|ipod/i.test(platform)
}

export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (
    target.isContentEditable ||
    target.getAttribute('contenteditable') === 'true' ||
    target.getAttribute('contenteditable') === ''
  ) {
    return true
  }
  const tag = target.tagName
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true
  const shadowActive = target.shadowRoot?.activeElement
  if (shadowActive && shadowActive !== target) {
    return isEditableTarget(shadowActive)
  }
  return false
}

// Chords are normalized to the produced character. Shift is kept for letters
// (Mod+Shift+P) but symbol chords are the character itself, so Shift+/ and ?
// are the same binding. Leader chords are stored as "Space <chord>".
export function normalizeKeyEvent(event: KeyboardEvent, mac: boolean): string {
  const parts = []
  const modifier = mac ? event.metaKey : event.ctrlKey
  if (modifier) parts.push('Mod')
  if (event.altKey) parts.push('Alt')
  const key = event.key
  const isLetter = key.length === 1 && /[a-z]/i.test(key)
  const isSymbol = key.length === 1 && !isLetter
  if (event.shiftKey && !isSymbol) parts.push('Shift')
  let name = key
  if (key === ' ') name = 'Space'
  else if (key.length === 1) name = key === '?' ? '?' : key.toUpperCase()
  parts.push(name)
  return parts.join('+')
}

export function bindingMatches(binding: string, pressed: string): boolean {
  const wanted = pressed.toLowerCase()
  return binding
    .split(',')
    .map((item) => item.trim().toLowerCase())
    .some((item) => item === wanted)
}

export function bindingUsesLeader(binding: string): boolean {
  return binding
    .split(',')
    .map((item) => item.trim())
    .some((item) => item.startsWith(`${LEADER} `))
}

export function loadKeymap(): Keymap {
  const standard = { ...STANDARD_KEYMAP }
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return standard
    const stored = JSON.parse(raw) as unknown
    if (!stored || typeof stored !== 'object') return standard
    for (const [id, binding] of Object.entries(stored as Record<string, unknown>)) {
      if (typeof binding === 'string' && Object.hasOwn(COMMAND_LABELS, id)) {
        standard[id] = binding
      }
    }
  } catch {
    // A corrupt or unavailable keymap falls back to the Standard preset.
  }
  return standard
}

export function saveKeymap(keymap: Keymap): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(keymap))
  } catch {
    // Remapping remains usable for this session when storage is unavailable.
  }
}

export function resetKeymap(): Keymap {
  const standard = { ...STANDARD_KEYMAP }
  saveKeymap(standard)
  return standard
}

export function assignBinding(keymap: Keymap, id: string, binding: string): Keymap {
  const next = { ...keymap }
  if (binding.trim()) next[id] = binding.trim()
  saveKeymap(next)
  return next
}

export type KeymapConflict = { binding: string; commands: string[] }

export function keymapConflicts(keymap: Keymap): KeymapConflict[] {
  const byBinding = new Map<string, string[]>()
  for (const [id, binding] of Object.entries(keymap)) {
    for (const item of binding.split(',')) {
      const key = item.trim().toLowerCase()
      if (!key) continue
      const current = byBinding.get(key) ?? []
      current.push(id)
      byBinding.set(key, current)
    }
  }
  return [...byBinding.entries()]
    .filter(([, commands]) => commands.length > 1)
    .map(([binding, commands]) => ({ binding, commands }))
}

export function findCommandForKey(keymap: Keymap, pressed: string): string | null {
  for (const [id, binding] of Object.entries(keymap)) {
    if (bindingMatches(binding, pressed)) return id
  }
  return null
}
