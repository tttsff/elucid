import {
  Prec,
  StateEffect,
  StateField,
  type Extension,
} from '@codemirror/state'
import {
  Decoration,
  EditorView,
  WidgetType,
  keymap,
  type DecorationSet,
} from '@codemirror/view'
import {
  advanceSuggestion,
  suggestionMatches,
  type InlineSuggestion,
} from './inlineCompletion'

/** Show a suggestion, or clear it with `null`. */
export const setInlineSuggestion =
  StateEffect.define<InlineSuggestion | null>()

class GhostTextWidget extends WidgetType {
  readonly text: string

  constructor(text: string) {
    super()
    this.text = text
  }

  eq(other: GhostTextWidget): boolean {
    return other.text === this.text
  }

  toDOM(): HTMLElement {
    const lines = this.text.split('\n')
    const wrapper = document.createElement('span')
    wrapper.className = 'cm-inline-suggestion'
    wrapper.setAttribute('aria-hidden', 'true')
    lines.forEach((line, index) => {
      if (index > 0) wrapper.appendChild(document.createElement('br'))
      const part = document.createElement('span')
      part.textContent = line
      wrapper.appendChild(part)
    })
    const hint = document.createElement('span')
    hint.className = 'cm-inline-suggestion-hint'
    hint.textContent = ' Tab'
    wrapper.appendChild(hint)
    return wrapper
  }

  ignoreEvent(): boolean {
    return true
  }
}

function decorationsFor(
  suggestion: InlineSuggestion | null,
  docLength: number,
): DecorationSet {
  if (!suggestion || suggestion.from > docLength) return Decoration.none
  return Decoration.set([
    Decoration.widget({
      widget: new GhostTextWidget(suggestion.text),
      side: 1,
    }).range(suggestion.from),
  ])
}

export const inlineSuggestionField = StateField.define<InlineSuggestion | null>({
  create: () => null,
  update(value, transaction) {
    for (const effect of transaction.effects) {
      if (effect.is(setInlineSuggestion)) return effect.value
    }
    if (!value) return null
    const doc = transaction.state.doc.toString()
    const selection = transaction.state.selection.main
    if (transaction.docChanged) {
      // Typing the suggested characters keeps the rest of the suggestion.
      return advanceSuggestion(value, doc, selection.head)
    }
    if (
      transaction.selection &&
      !suggestionMatches(value, doc, selection.head, selection.anchor)
    ) {
      return null
    }
    return value
  },
  provide: (field) =>
    EditorView.decorations.compute([field], (state) =>
      decorationsFor(state.field(field), state.doc.length),
    ),
})

/** The visible suggestion, if it still matches the document and cursor. */
export function currentInlineSuggestion(
  view: EditorView,
): InlineSuggestion | null {
  const suggestion = view.state.field(inlineSuggestionField, false) ?? null
  if (!suggestion) return null
  const selection = view.state.selection.main
  return suggestionMatches(
    suggestion,
    view.state.doc.toString(),
    selection.head,
    selection.anchor,
  )
    ? suggestion
    : null
}

/** Insert the suggestion at the cursor. Returns false when none is shown. */
export function acceptInlineSuggestion(view: EditorView): boolean {
  const suggestion = currentInlineSuggestion(view)
  if (!suggestion) return false
  view.dispatch({
    changes: {
      from: suggestion.from,
      insert: suggestion.text,
    },
    selection: { anchor: suggestion.from + suggestion.text.length },
    effects: setInlineSuggestion.of(null),
    userEvent: 'input.complete',
    scrollIntoView: true,
  })
  return true
}

export function dismissInlineSuggestion(view: EditorView): boolean {
  if (!currentInlineSuggestion(view)) return false
  view.dispatch({ effects: setInlineSuggestion.of(null) })
  return true
}

/**
 * Ghost-text extension. Tab accepts and Escape dismisses only while a
 * suggestion is visible; otherwise both keys keep their normal behaviour.
 */
export function inlineCompletionExtension(): Extension {
  return [
    inlineSuggestionField,
    Prec.highest(
      keymap.of([
        { key: 'Tab', run: acceptInlineSuggestion },
        { key: 'Escape', run: dismissInlineSuggestion },
      ]),
    ),
    EditorView.theme({
      '.cm-inline-suggestion': {
        color: 'var(--ink-faint)',
        fontStyle: 'italic',
        pointerEvents: 'none',
      },
      '.cm-inline-suggestion-hint': {
        fontStyle: 'normal',
        fontSize: '0.62rem',
        marginLeft: '6px',
        padding: '0 4px',
        border: '1px solid var(--hairline)',
        borderRadius: '4px',
        color: 'var(--ink-muted)',
      },
    }),
  ]
}
