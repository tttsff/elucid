import { RangeSetBuilder, StateEffect, StateField } from '@codemirror/state'
import {
  Decoration,
  EditorView,
  GutterMarker,
  ViewPlugin,
  gutter,
  keymap,
  type ViewUpdate,
} from '@codemirror/view'
import {
  getDebugState,
  subscribeDebug,
  toggleDebugBreakpoint,
} from './store'

const refreshDebug = StateEffect.define<number>()

const debugEpoch = StateField.define<number>({
  create: () => 0,
  update(value, transaction) {
    for (const effect of transaction.effects) {
      if (effect.is(refreshDebug)) return effect.value
    }
    return value
  },
})

class BreakpointMarker extends GutterMarker {
  toDOM() {
    const marker = document.createElement('span')
    marker.className = 'cm-debug-breakpoint'
    marker.title = 'Breakpoint'
    return marker
  }
}

const breakpointMarker = new BreakpointMarker()

class CurrentMarker extends GutterMarker {
  toDOM() {
    const marker = document.createElement('span')
    marker.className = 'cm-debug-current'
    marker.title = 'Paused here'
    return marker
  }
}

const currentMarker = new CurrentMarker()

function relativePath(path: string, projectRoot: string): string {
  const root = projectRoot.replace(/\/$/, '')
  return path.startsWith(`${root}/`) ? path.slice(root.length + 1) : path
}

function pausedLine(path: string): number | null {
  const debug = getDebugState()
  if (debug.snapshot?.status !== 'stopped') return null
  const frame =
    debug.frames.find((item) => item.id === debug.selectedFrame) ?? debug.frames[0]
  if (!frame?.path || frame.line < 1) return null
  return relativePath(frame.path, debug.projectRoot) === path ? frame.line : null
}

const syncDebug = ViewPlugin.define((view) => {
  let epoch = 0
  const unsubscribe = subscribeDebug(() => {
    epoch += 1
    queueMicrotask(() => {
      if (view.dom.isConnected) {
        view.dispatch({ effects: refreshDebug.of(epoch) })
      }
    })
  })
  return {
    update(_update: ViewUpdate) {},
    destroy() {
      unsubscribe()
    },
  }
})

export function createDebugExtension(path: string) {
  return [
    debugEpoch,
    syncDebug,
    gutter({
      class: 'cm-debug-gutter',
      markers: (view) => {
        view.state.field(debugEpoch)
        const builder = new RangeSetBuilder<GutterMarker>()
        const lines = new Set(
          getDebugState()
            .breakpoints.filter((breakpoint) => breakpoint.path === path)
            .map((breakpoint) => breakpoint.line),
        )
        const stopped = pausedLine(path)
        for (let number = 1; number <= view.state.doc.lines; number += 1) {
          if (number !== stopped && !lines.has(number)) continue
          const line = view.state.doc.line(number)
          builder.add(
            line.from,
            line.from,
            number === stopped ? currentMarker : breakpointMarker,
          )
        }
        return builder.finish()
      },
      domEventHandlers: {
        mousedown(view, line) {
          toggleDebugBreakpoint(path, view.state.doc.lineAt(line.from).number)
          return true
        },
      },
    }),
    EditorView.decorations.compute(['doc', debugEpoch], (editorState) => {
      const line = pausedLine(path)
      if (!line || line > editorState.doc.lines) return Decoration.none
      return Decoration.set([
        Decoration.line({ class: 'cm-debug-current-line' }).range(
          editorState.doc.line(line).from,
        ),
      ])
    }),
    keymap.of([
      {
        key: 'F9',
        run: (view) => {
          toggleDebugBreakpoint(
            path,
            view.state.doc.lineAt(view.state.selection.main.head).number,
          )
          return true
        },
      },
    ]),
  ]
}
