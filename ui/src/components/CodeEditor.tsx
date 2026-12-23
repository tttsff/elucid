import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react'
import { createPortal } from 'react-dom'
import { basicSetup } from 'codemirror'
import { Compartment, EditorState, Prec, type Extension } from '@codemirror/state'
import { EditorView, keymap } from '@codemirror/view'
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { tags } from '@lezer/highlight'
import { shikiLanguageFor } from '../syntax'
import type { Theme } from '../theme'
import {
  computeRevealSelection,
  createTestDecorationExtension,
  syncTestGutterAccessibility,
  testDecorationProfiles,
  testStatusLabel,
  type CodeEditorReveal,
  type TestDecorationCallbacks,
  type TestEditorDecoration,
  type TestMenuRequest,
} from './testDecorations'

export type CodeEditorProps = {
  value: string
  language: string | null
  path: string
  theme: Theme
  ariaLabel?: string
  focusRequest?: number
  onChange: (value: string) => void
  onSave?: () => void
  onFocusRequestHandled?: () => void
  testDecorations?: TestEditorDecoration[]
  onRunTest?: (itemId: string, profileId: string) => void
  onCursorLineChange?: (line: number) => void
  reveal?: CodeEditorReveal | null
  onOpenTest?: (itemId: string) => void
  onRevealHandled?: () => void
}

const EMPTY_TEST_DECORATIONS: TestEditorDecoration[] = []

const highlightStyle = HighlightStyle.define([
  {
    tag: [
      tags.keyword,
      tags.controlKeyword,
      tags.definitionKeyword,
      tags.moduleKeyword,
      tags.operatorKeyword,
      tags.self,
    ],
    class: 'cm-token-keyword',
  },
  {
    tag: [
      tags.string,
      tags.character,
      tags.regexp,
      tags.escape,
      tags.attributeValue,
    ],
    class: 'cm-token-string',
  },
  {
    tag: [
      tags.number,
      tags.integer,
      tags.float,
      tags.bool,
      tags.null,
      tags.atom,
      tags.unit,
    ],
    class: 'cm-token-constant',
  },
  {
    tag: [tags.comment, tags.lineComment, tags.blockComment, tags.docComment],
    class: 'cm-token-comment',
  },
  {
    tag: [
      tags.variableName,
      tags.propertyName,
      tags.attributeName,
      tags.labelName,
    ],
    class: 'cm-token-variable',
  },
  {
    tag: [
      tags.function(tags.variableName),
      tags.function(tags.propertyName),
    ],
    class: 'cm-token-function',
  },
  {
    tag: [tags.typeName, tags.className, tags.namespace],
    class: 'cm-token-type',
  },
  {
    tag: [tags.tagName, tags.angleBracket],
    class: 'cm-token-tag',
  },
  {
    tag: [
      tags.operator,
      tags.arithmeticOperator,
      tags.logicOperator,
      tags.compareOperator,
      tags.updateOperator,
      tags.definitionOperator,
      tags.typeOperator,
      tags.controlOperator,
      tags.derefOperator,
      tags.bitwiseOperator,
    ],
    class: 'cm-token-operator',
  },
  {
    tag: [
      tags.punctuation,
      tags.separator,
      tags.bracket,
      tags.brace,
      tags.paren,
      tags.squareBracket,
      tags.contentSeparator,
    ],
    class: 'cm-token-punctuation',
  },
  {
    tag: [
      tags.meta,
      tags.annotation,
      tags.documentMeta,
      tags.processingInstruction,
    ],
    class: 'cm-token-meta',
  },
  { tag: [tags.invalid], class: 'cm-token-invalid' },
])

const editorTheme = EditorView.theme({
  '&': {
    height: '100%',
    backgroundColor: 'transparent',
    color: 'var(--ink-primary)',
  },
  '&.cm-focused': { outline: 'none' },
  '.cm-scroller': {
    fontFamily: 'var(--font-mono)',
    fontSize: '0.76rem',
    lineHeight: '1.65',
  },
  '.cm-content': {
    caretColor: 'var(--signal)',
    padding: '10px 0',
  },
  '.cm-line': { padding: '0 12px' },
  '.cm-gutters': {
    backgroundColor: 'transparent',
    border: 'none',
    borderRight: '1px solid var(--hairline)',
    color: 'var(--ink-faint)',
  },
  '.cm-lineNumbers .cm-gutterElement': { padding: '0 10px 0 14px' },
  '.cm-activeLine': { backgroundColor: 'var(--editor-active-line)' },
  '.cm-activeLineGutter': {
    backgroundColor: 'var(--editor-active-line)',
    color: 'var(--ink-body)',
  },
  '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection':
    { backgroundColor: 'var(--editor-selection)' },
  '.cm-cursor, .cm-dropCursor': { borderLeftColor: 'var(--signal)' },
  '.cm-panels': {
    backgroundColor: 'var(--panel-raised)',
    color: 'var(--ink-primary)',
    borderColor: 'var(--hairline)',
  },
  '.cm-tooltip': {
    backgroundColor: 'var(--panel-raised)',
    border: '1px solid var(--hairline)',
    color: 'var(--ink-primary)',
  },
  '.cm-tooltip-autocomplete > ul > li[aria-selected]': {
    backgroundColor: 'var(--secondary)',
    color: 'var(--ink-primary)',
  },
  '.cm-panel.cm-search': {
    padding: '6px 8px',
    borderTop: '1px solid var(--hairline)',
  },
  '.cm-panel.cm-search .cm-textfield, .cm-panel.cm-search .cm-button': {
    backgroundColor: 'var(--code-bg)',
    backgroundImage: 'none',
    color: 'var(--ink-primary)',
    border: '1px solid var(--hairline)',
    borderRadius: '6px',
    fontFamily: 'var(--font-mono)',
    fontSize: '0.68rem',
    padding: '4px 6px',
  },
  '.cm-panel.cm-search .cm-button:hover': {
    backgroundColor: 'var(--secondary)',
  },
  '.cm-panel.cm-search .cm-textfield:focus, .cm-panel.cm-search .cm-button:focus-visible': {
    outline: '2px solid var(--signal)',
    outlineOffset: '1px',
  },
  '.cm-panel.cm-search input[type=checkbox]': { accentColor: 'var(--signal)' },
  '.cm-panel.cm-search label': { color: 'var(--ink-muted)' },
  '.cm-panel.cm-search [name=close]': { color: 'var(--ink-muted)' },
  '.cm-searchMatch': { backgroundColor: 'var(--editor-search-match)' },
  '.cm-searchMatch.cm-searchMatch-selected': {
    backgroundColor: 'var(--editor-search-match-selected)',
  },
  '.cm-foldPlaceholder': {
    backgroundColor: 'var(--secondary)',
    border: 'none',
    color: 'var(--ink-muted)',
  },
  '.cm-matchingBracket': {
    backgroundColor: 'transparent',
    outline: '1px solid var(--signal)',
  },
})

async function loadLanguageExtension(
  language: string | null,
  path: string,
): Promise<Extension> {
  const id = shikiLanguageFor({ language, path })
  switch (id) {
    case 'javascript':
    case 'jsx':
    case 'typescript':
    case 'tsx': {
      const { javascript } = await import('@codemirror/lang-javascript')
      return javascript({
        jsx: id === 'jsx' || id === 'tsx',
        typescript: id === 'typescript' || id === 'tsx',
      })
    }
    case 'python': {
      const { python } = await import('@codemirror/lang-python')
      return python()
    }
    case 'java': {
      const { java } = await import('@codemirror/lang-java')
      return java()
    }
    case 'go': {
      const { go } = await import('@codemirror/lang-go')
      return go()
    }
    case 'rust': {
      const { rust } = await import('@codemirror/lang-rust')
      return rust()
    }
    case 'yaml': {
      const { yaml } = await import('@codemirror/lang-yaml')
      return yaml()
    }
    case 'json': {
      const { json } = await import('@codemirror/lang-json')
      return json()
    }
    case 'markdown': {
      const { markdown } = await import('@codemirror/lang-markdown')
      return markdown()
    }
    case 'html': {
      const { html } = await import('@codemirror/lang-html')
      return html()
    }
    case 'css': {
      const { css } = await import('@codemirror/lang-css')
      return css()
    }
    case 'sql': {
      const { sql } = await import('@codemirror/lang-sql')
      return sql()
    }
    default:
      return []
  }
}

type TestActionMenuItem = {
  key: string
  label: string
  reason?: string | null
  disabled?: boolean
  onSelect?: () => void
}

function testMenuLabel(request: TestMenuRequest): string {
  if (request.items.length === 1) {
    const item = request.items[0]
    return `Test actions for ${item.label}, ${testStatusLabel(item.status)}`
  }
  return `Test actions for ${request.items.length} test definitions at line ${request.line}`
}

function buildTestActionMenuItems(
  request: TestMenuRequest,
  onRunTest: (itemId: string, profileId: string) => void,
  onOpenTest: (itemId: string) => void,
): TestActionMenuItem[] {
  const items: TestActionMenuItem[] = []
  for (const decoration of request.items) {
    if (decoration.runnable) {
      for (const profile of testDecorationProfiles(decoration)) {
        items.push({
          key: `${decoration.id}:${profile.id}`,
          label: `${profile.label} ${decoration.label}`,
          reason: profile.supported
            ? null
            : (profile.reason ?? 'Not supported for this project.'),
          disabled: !profile.supported,
          onSelect: () => onRunTest(decoration.id, profile.id),
        })
      }
    } else {
      items.push({
        key: `${decoration.id}:not-runnable`,
        label: `${decoration.label} — ${testStatusLabel(decoration.status)}, not individually runnable`,
        disabled: true,
      })
    }
    if (decoration.status === 'failed' || decoration.status === 'errored') {
      items.push({
        key: `${decoration.id}:failure`,
        label: `Open failure for ${decoration.label}`,
        onSelect: () => onOpenTest(decoration.id),
      })
    }
  }
  return items
}

function TestActionsMenu({
  request,
  onClose,
  onRunTest,
  onOpenTest,
}: {
  request: TestMenuRequest
  onClose: (returnFocus: boolean) => void
  onRunTest: (itemId: string, profileId: string) => void
  onOpenTest: (itemId: string) => void
}) {
  const menuRef = useRef<HTMLDivElement | null>(null)
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([])
  const items = buildTestActionMenuItems(request, onRunTest, onOpenTest)

  useEffect(() => {
    const firstEnabled = items.findIndex((item) => !item.disabled)
    const target =
      firstEnabled >= 0 ? firstEnabled : items.length > 0 ? 0 : -1
    if (target >= 0) itemRefs.current[target]?.focus()
    else menuRef.current?.focus()
    // Focus the first usable item when the menu mounts.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  useEffect(() => {
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target
      if (!(target instanceof Node)) return
      if (menuRef.current?.contains(target)) return
      if (target instanceof Element && target.closest('.cm-test-gutter')) {
        return
      }
      onClose(false)
    }
    document.addEventListener('pointerdown', handlePointerDown)
    return () => document.removeEventListener('pointerdown', handlePointerDown)
  }, [onClose])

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
      onClose(true)
    } else if (event.key === 'Tab') {
      onClose(true)
    }
  }

  const left = Math.max(
    4,
    Math.min(request.anchor.x, Math.max(0, window.innerWidth - 300)),
  )
  const top = Math.max(
    4,
    Math.min(request.anchor.y, Math.max(0, window.innerHeight - 120)),
  )

  return (
    <div
      ref={menuRef}
      className="test-menu code-editor-test-menu"
      role="menu"
      aria-label={testMenuLabel(request)}
      tabIndex={-1}
      style={{ position: 'fixed', left, top, zIndex: 60 }}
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
            item.onSelect?.()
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

export function CodeEditor({
  value,
  language,
  path,
  theme,
  ariaLabel = 'Code editor',
  focusRequest,
  onChange,
  onSave,
  onFocusRequestHandled,
  testDecorations = EMPTY_TEST_DECORATIONS,
  onRunTest,
  onCursorLineChange,
  reveal = null,
  onOpenTest,
  onRevealHandled,
}: CodeEditorProps) {
  const hostRef = useRef<HTMLDivElement | null>(null)
  const viewRef = useRef<EditorView | null>(null)
  const onChangeRef = useRef(onChange)
  const onSaveRef = useRef(onSave)
  const onRunTestRef = useRef(onRunTest)
  const onOpenTestRef = useRef(onOpenTest)
  const onCursorLineChangeRef = useRef(onCursorLineChange)
  const onRevealHandledRef = useRef(onRevealHandled)
  const lastCursorLineRef = useRef<number | null>(null)
  const handledRevealTokenRef = useRef<number | null>(null)
  const [testMenu, setTestMenu] = useState<TestMenuRequest | null>(null)
  const testMenuRef = useRef<TestMenuRequest | null>(null)
  const languageCompartment = useMemo(() => new Compartment(), [])
  const testDecorationsCompartment = useMemo(() => new Compartment(), [])
  const decorationCallbacks = useMemo<TestDecorationCallbacks>(
    () => ({
      runTest: (itemId, profileId) => onRunTestRef.current?.(itemId, profileId),
      openTest: (itemId) => onOpenTestRef.current?.(itemId),
      openMenu: (request) => setTestMenu(request),
    }),
    [],
  )

  useEffect(() => {
    onChangeRef.current = onChange
  }, [onChange])

  useEffect(() => {
    onSaveRef.current = onSave
  }, [onSave])

  useEffect(() => {
    onRunTestRef.current = onRunTest
  }, [onRunTest])

  useEffect(() => {
    onOpenTestRef.current = onOpenTest
  }, [onOpenTest])

  useEffect(() => {
    onCursorLineChangeRef.current = onCursorLineChange
  }, [onCursorLineChange])

  useEffect(() => {
    onRevealHandledRef.current = onRevealHandled
  }, [onRevealHandled])

  useEffect(() => {
    testMenuRef.current = testMenu
  }, [testMenu])

  useEffect(() => {
    const host = hostRef.current
    if (!host) return
    const state = EditorState.create({
      doc: value,
      extensions: [
        basicSetup,
        editorTheme,
        syntaxHighlighting(highlightStyle),
        languageCompartment.of([]),
        testDecorationsCompartment.of([]),
        EditorView.contentAttributes.of({
          'aria-label': ariaLabel,
          spellcheck: 'false',
        }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            onChangeRef.current(update.state.doc.toString())
          }
          if (update.selectionSet || update.docChanged) {
            const line = update.state.doc.lineAt(
              update.state.selection.main.head,
            ).number
            if (line !== lastCursorLineRef.current) {
              lastCursorLineRef.current = line
              onCursorLineChangeRef.current?.(line)
            }
          }
        }),
        Prec.highest(
          keymap.of([
            {
              key: 'Mod-s',
              preventDefault: true,
              run: () => {
                onSaveRef.current?.()
                return true
              },
            },
          ]),
        ),
      ],
    })
    const view = new EditorView({ state, parent: host })
    viewRef.current = view
    lastCursorLineRef.current = view.state.doc.lineAt(
      view.state.selection.main.head,
    ).number
    onCursorLineChangeRef.current?.(lastCursorLineRef.current)
    return () => {
      view.destroy()
      if (viewRef.current === view) viewRef.current = null
    }
    // The view is recreated by the caller (tab/path key) when switching files.
    // Language/theme and test-decoration updates happen through compartments.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  useEffect(() => {
    const view = viewRef.current
    if (!view) return
    view.dispatch({
      effects: testDecorationsCompartment.reconfigure(
        createTestDecorationExtension(testDecorations, decorationCallbacks),
      ),
    })
    syncTestGutterAccessibility(view)
  }, [testDecorations, testDecorationsCompartment, decorationCallbacks])

  useEffect(() => {
    if (!reveal) return
    const view = viewRef.current
    if (!view) return
    if (handledRevealTokenRef.current === reveal.token) return
    const selection = computeRevealSelection(
      view.state.doc,
      reveal.line,
      reveal.column,
    )
    if (!selection) return
    handledRevealTokenRef.current = reveal.token
    view.dispatch({
      selection: { anchor: selection.from, head: selection.to },
      effects: EditorView.scrollIntoView(selection.from, { y: 'center' }),
    })
    view.focus()
    onRevealHandledRef.current?.()
  }, [reveal])

  useEffect(() => {
    if (focusRequest === undefined) return
    const view = viewRef.current
    if (!view) return
    view.focus()
    onFocusRequestHandled?.()
  }, [focusRequest, onFocusRequestHandled])

  useEffect(() => {
    const view = viewRef.current
    if (!view) return
    if (view.state.doc.toString() === value) return
    view.dispatch({
      changes: {
        from: 0,
        to: view.state.doc.length,
        insert: value,
      },
    })
  }, [value])

  useEffect(() => {
    const view = viewRef.current
    if (!view) return
    let cancelled = false
    void loadLanguageExtension(language, path)
      .then((extension) => {
        if (cancelled) return
        view.dispatch({
          effects: languageCompartment.reconfigure(extension),
        })
      })
      .catch(() => {
        if (cancelled) return
        view.dispatch({ effects: languageCompartment.reconfigure([]) })
      })
    return () => {
      cancelled = true
    }
  }, [language, languageCompartment, path])

  const closeTestMenu = useCallback((returnFocus: boolean) => {
    const current = testMenuRef.current
    setTestMenu(null)
    if (returnFocus) current?.returnFocus?.focus()
  }, [])

  return (
    <>
      <div
        ref={hostRef}
        className={`code-editor code-editor-${theme}${
          testDecorations.length > 0 ? ' has-test-decorations' : ''
        }`}
        data-language={language ?? 'text'}
        data-test-decoration-count={testDecorations.length}
      />
      {testMenu && typeof document !== 'undefined'
        ? createPortal(
            <TestActionsMenu
              key={`${testMenu.line}:${testMenu.anchor.x}:${testMenu.anchor.y}:${testMenu.items
                .map((item) => item.id)
                .join(',')}`}
              request={testMenu}
              onClose={closeTestMenu}
              onRunTest={(itemId, profileId) => {
                closeTestMenu(true)
                onRunTestRef.current?.(itemId, profileId)
              }}
              onOpenTest={(itemId) => {
                closeTestMenu(true)
                onOpenTestRef.current?.(itemId)
              }}
            />,
            document.body,
          )
        : null}
    </>
  )
}
