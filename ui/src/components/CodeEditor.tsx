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
import { forceLinting, linter } from '@codemirror/lint'
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { tags } from '@lezer/highlight'
import { shikiLanguageFor } from '../syntax'
import { createGitGutterExtension } from '../editor/gitGutter'
import type { GitGutterMark } from '../editor/gitGutterDiff'
import type { LspDiagnostic } from '../lspClient'
import { toCodeMirrorDiagnostics } from '../lspDiagnostics'
import type { Theme } from '../theme'
import type { InlineSuggestion } from '../editor/inlineCompletion'
import {
  inlineCompletionExtension,
  setInlineSuggestion,
} from '../editor/inlineCompletionExtension'
import {
  captureTestMarkerFocus,
  computeRevealSelection,
  createTestDecorationExtension,
  describeTestGutterControl,
  restoreTestMarkerFocus,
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
  gitGutter?: GitGutterMark[]
  onRunTest?: (itemId: string, profileId: string) => void
  onCursorLineChange?: (line: number) => void
  reveal?: CodeEditorReveal | null
  onOpenTest?: (itemId: string) => void
  onRevealHandled?: () => void
  diagnostics?: LspDiagnostic[]
  onCompletionRequest?: (position: {
    line: number
    character: number
  }) => void
  onDefinitionRequest?: (position: {
    line: number
    character: number
  }) => void
  onReferencesRequest?: (position: {
    line: number
    character: number
  }) => void
  onMultiCursorCompletionRequest?: (
    positions: Array<{ line: number; character: number }>,
  ) => void
  extraExtensions?: Extension
  /** Show inline suggestions from a local model (ghost text, Tab accepts). */
  inlineCompletion?: boolean
  inlineSuggestion?: InlineSuggestion | null
  onInlineEdit?: (edit: { doc: string; head: number }) => void
}

const EMPTY_TEST_DECORATIONS: TestEditorDecoration[] = []
const EMPTY_GIT_GUTTER: GitGutterMark[] = []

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
  const enabledIndexes = items
    .map((item, index) => (item.disabled ? -1 : index))
    .filter((index) => index >= 0)

  useEffect(() => {
    const first = enabledIndexes[0]
    if (first !== undefined) itemRefs.current[first]?.focus()
    else menuRef.current?.focus()
    // Focus the first usable item when the menu mounts.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  useEffect(() => {
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target
      if (!(target instanceof Node)) return
      if (menuRef.current?.contains(target)) return
      const gutter =
        target instanceof Element ? target.closest('.cm-test-gutter') : null
      if (gutter) {
        const trigger = request.returnFocus
        if (trigger && (trigger === target || trigger.contains(target))) {
          return
        }
        // Another gutter control is about to activate. The primary Run
        // button prevents mousedown focus to preserve the caret, so simply
        // unmounting the menu here would drop focus to <body>. Deliberately
        // return it to the menu's trigger/replacement (or the editor).
        onClose(true)
        return
      }
      onClose(false)
    }
    document.addEventListener('pointerdown', handlePointerDown)
    return () => document.removeEventListener('pointerdown', handlePointerDown)
  }, [onClose, request.returnFocus])

  function handleKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      if (enabledIndexes.length === 0) return
      const current = itemRefs.current.findIndex(
        (item) => item === document.activeElement,
      )
      if (current < 0) {
        const edge =
          event.key === 'ArrowDown'
            ? enabledIndexes[0]
            : enabledIndexes[enabledIndexes.length - 1]
        itemRefs.current[edge]?.focus()
        return
      }
      const next =
        event.key === 'ArrowDown'
          ? (enabledIndexes.find((index) => index > current) ??
            enabledIndexes[0])
          : ([...enabledIndexes].reverse().find((index) => index < current) ??
            enabledIndexes[enabledIndexes.length - 1])
      itemRefs.current[next]?.focus()
    } else if (event.key === 'Home') {
      event.preventDefault()
      const first = enabledIndexes[0]
      if (first !== undefined) itemRefs.current[first]?.focus()
    } else if (event.key === 'End') {
      event.preventDefault()
      const last = enabledIndexes[enabledIndexes.length - 1]
      if (last !== undefined) itemRefs.current[last]?.focus()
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
  gitGutter = EMPTY_GIT_GUTTER,
  onRunTest,
  onCursorLineChange,
  reveal = null,
  onOpenTest,
  onRevealHandled,
  diagnostics = [],
  onCompletionRequest,
  onDefinitionRequest,
  onReferencesRequest,
  onMultiCursorCompletionRequest,
  extraExtensions,
  inlineCompletion = false,
  inlineSuggestion = null,
  onInlineEdit,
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
  const gitGutterCompartment = useMemo(() => new Compartment(), [])
  const lintCompartment = useMemo(() => new Compartment(), [])
  const inlineCompartment = useMemo(() => new Compartment(), [])
  const onInlineEditRef = useRef(onInlineEdit)
  const diagnosticsRef = useRef(diagnostics)
  const onCompletionRequestRef = useRef(onCompletionRequest)
  const onDefinitionRequestRef = useRef(onDefinitionRequest)
  const onReferencesRequestRef = useRef(onReferencesRequest)
  const onMultiCursorCompletionRequestRef = useRef(
    onMultiCursorCompletionRequest,
  )
  const decorationCallbacks = useMemo<TestDecorationCallbacks>(
    () => ({
      runTest: (itemId, profileId) => onRunTestRef.current?.(itemId, profileId),
      openTest: (itemId) => onOpenTestRef.current?.(itemId),
      openMenu: (request) => setTestMenu(request),
    }),
    [],
  )

  useEffect(() => {
    onCompletionRequestRef.current = onCompletionRequest
  }, [onCompletionRequest])

  useEffect(() => {
    onDefinitionRequestRef.current = onDefinitionRequest
  }, [onDefinitionRequest])

  useEffect(() => {
    onReferencesRequestRef.current = onReferencesRequest
  }, [onReferencesRequest])

  useEffect(() => {
    onMultiCursorCompletionRequestRef.current =
      onMultiCursorCompletionRequest
  }, [onMultiCursorCompletionRequest])

  useEffect(() => {
    diagnosticsRef.current = diagnostics
  }, [diagnostics])

  useEffect(() => {
    onInlineEditRef.current = onInlineEdit
  }, [onInlineEdit])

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
        extraExtensions ?? [],
        editorTheme,
        syntaxHighlighting(highlightStyle),
        languageCompartment.of([]),
        testDecorationsCompartment.of([]),
        gitGutterCompartment.of(createGitGutterExtension(gitGutter)),
        inlineCompartment.of([]),
        lintCompartment.of(
          linter(
            (view) =>
              toCodeMirrorDiagnostics(view.state.doc, diagnosticsRef.current),
            { delay: 100 },
          ),
        ),
        EditorView.contentAttributes.of({
          'aria-label': ariaLabel,
          spellcheck: 'false',
        }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            onChangeRef.current(update.state.doc.toString())
            const typed = update.transactions.some(
              (transaction) =>
                transaction.isUserEvent('input') &&
                !transaction.isUserEvent('input.complete'),
            )
            const selection = update.state.selection
            if (typed && selection.ranges.length === 1) {
              onInlineEditRef.current?.({
                doc: update.state.doc.toString(),
                head: selection.main.head,
              })
            }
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
              key: 'Ctrl-Space',
              run: (view) => {
                const head = view.state.selection.main.head
                const line = view.state.doc.lineAt(head)
                onCompletionRequestRef.current?.({
                  line: line.number - 1,
                  character: head - line.from,
                })
                return true
              },
            },
            {
              key: 'Alt-/',
              run: (view) => {
                onMultiCursorCompletionRequestRef.current?.(
                  view.state.selection.ranges.map((range) => {
                    const line = view.state.doc.lineAt(range.head)
                    return {
                      line: line.number - 1,
                      character: range.head - line.from,
                    }
                  }),
                )
                return true
              },
            },
            {
              key: 'Alt-i',
              run: (view) => {
                onMultiCursorCompletionRequestRef.current?.(
                  view.state.selection.ranges.map((range) => {
                    const line = view.state.doc.lineAt(range.head)
                    return {
                      line: line.number - 1,
                      character: range.head - line.from,
                    }
                  }),
                )
                return true
              },
            },
            {
              key: 'F12',
              run: (view) => {
                const head = view.state.selection.main.head
                const line = view.state.doc.lineAt(head)
                onDefinitionRequestRef.current?.({
                  line: line.number - 1,
                  character: head - line.from,
                })
                return true
              },
            },
            {
              key: 'Shift-F12',
              run: (view) => {
                const head = view.state.selection.main.head
                const line = view.state.doc.lineAt(head)
                onReferencesRequestRef.current?.({
                  line: line.number - 1,
                  character: head - line.from,
                })
                return true
              },
            },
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
    diagnosticsRef.current = diagnostics
    const view = viewRef.current
    if (!view) return
    view.dispatch({
      effects: lintCompartment.reconfigure(
        linter(
          (current) =>
            toCodeMirrorDiagnostics(current.state.doc, diagnosticsRef.current),
          { delay: 100 },
        ),
      ),
    })
    forceLinting(view)
  }, [diagnostics, lintCompartment])

  useEffect(() => {
    const view = viewRef.current
    if (!view) return
    view.dispatch({
      effects: inlineCompartment.reconfigure(
        inlineCompletion ? inlineCompletionExtension() : [],
      ),
    })
  }, [inlineCompletion, inlineCompartment])

  useEffect(() => {
    const view = viewRef.current
    if (!view || !inlineCompletion) return
    view.dispatch({ effects: setInlineSuggestion.of(inlineSuggestion) })
  }, [inlineSuggestion, inlineCompletion])

  useEffect(() => {
    const view = viewRef.current
    if (!view) return
    const focusedMarker = captureTestMarkerFocus(view)
    view.dispatch({
      effects: testDecorationsCompartment.reconfigure(
        createTestDecorationExtension(testDecorations, decorationCallbacks),
      ),
    })
    syncTestGutterAccessibility(view)
    // Owner/status updates rebuild marker DOM. Put keyboard focus back on the
    // replacement control (or the editor) instead of letting it fall to body.
    if (focusedMarker) restoreTestMarkerFocus(view, focusedMarker)
  }, [testDecorations, testDecorationsCompartment, decorationCallbacks])

  useEffect(() => {
    const view = viewRef.current
    if (!view) return
    view.dispatch({
      effects: gitGutterCompartment.reconfigure(
        createGitGutterExtension(gitGutter),
      ),
    })
  }, [gitGutter, gitGutterCompartment])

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
    if (!returnFocus) return
    const target = current?.returnFocus ?? null
    if (target && target.isConnected) {
      target.focus()
      return
    }
    const view = viewRef.current
    if (!view) return
    if (current?.returnFocusControl) {
      restoreTestMarkerFocus(view, {
        area: 'gutter',
        line: current.line,
        control: current.returnFocusControl,
      })
      return
    }
    const described = target ? describeTestGutterControl(target) : null
    if (described) {
      restoreTestMarkerFocus(view, { area: 'gutter', ...described })
      return
    }
    view.focus()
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
        data-git-gutter-count={gitGutter.length}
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
