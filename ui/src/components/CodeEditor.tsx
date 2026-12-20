import { useEffect, useMemo, useRef } from 'react'
import { basicSetup } from 'codemirror'
import { Compartment, EditorState, Prec, type Extension } from '@codemirror/state'
import { EditorView, keymap } from '@codemirror/view'
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { tags } from '@lezer/highlight'
import { shikiLanguageFor } from '../syntax'
import type { Theme } from '../theme'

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
}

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
}: CodeEditorProps) {
  const hostRef = useRef<HTMLDivElement | null>(null)
  const viewRef = useRef<EditorView | null>(null)
  const onChangeRef = useRef(onChange)
  const onSaveRef = useRef(onSave)
  const languageCompartment = useMemo(() => new Compartment(), [])

  useEffect(() => {
    onChangeRef.current = onChange
  }, [onChange])

  useEffect(() => {
    onSaveRef.current = onSave
  }, [onSave])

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
        EditorView.contentAttributes.of({
          'aria-label': ariaLabel,
          spellcheck: 'false',
        }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) onChangeRef.current(update.state.doc.toString())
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
    return () => {
      view.destroy()
      if (viewRef.current === view) viewRef.current = null
    }
    // The view is recreated by the caller (tab/path key) when switching files.
    // Language/theme updates happen through compartments/extensions.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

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

  return (
    <div
      ref={hostRef}
      className={`code-editor code-editor-${theme}`}
      data-language={language ?? 'text'}
    />
  )
}
