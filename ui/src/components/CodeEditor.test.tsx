import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { undo } from '@codemirror/commands'
import { EditorView } from '@codemirror/view'
import type { TestProfile } from '../types'
import { CodeEditor } from './CodeEditor'
import type { TestEditorDecoration } from './testDecorations'

function profiles(): TestProfile[] {
  return [
    { id: 'run', label: 'Run', kind: 'run', supported: true, reason: null },
    { id: 'watch', label: 'Watch', kind: 'watch', supported: true, reason: null },
    {
      id: 'coverage',
      label: 'Coverage',
      kind: 'coverage',
      supported: false,
      reason: 'no coverage tool',
    },
    {
      id: 'debug',
      label: 'Debug',
      kind: 'debug',
      supported: false,
      reason: 'no debugger',
    },
  ]
}

function decoration(
  overrides: Partial<TestEditorDecoration> & { id: string },
): TestEditorDecoration {
  return {
    label: overrides.id,
    line: 1,
    status: 'notRun',
    runnable: true,
    profiles: profiles(),
    ...overrides,
  }
}

function editorNode(container: HTMLElement): HTMLElement {
  return container.querySelector('.cm-editor') as HTMLElement
}

function viewFor(container: HTMLElement): EditorView {
  const view = EditorView.findFromDOM(editorNode(container))
  if (!view) throw new Error('CodeMirror view was not found')
  return view
}

describe('CodeEditor', () => {
  it('mounts CodeMirror with the accessible label and handles the save chord', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    const onSave = vi.fn()
    const { container } = render(
      <CodeEditor
        value="const value = 1"
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={onChange}
        onSave={onSave}
      />,
    )

    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    expect(container.querySelector('.cm-editor')).not.toBeNull()
    editor.focus()
    await user.keyboard('{Control>}s{/Control}')
    await waitFor(() => expect(onSave).toHaveBeenCalled())
  })

  it('opens the in-editor find panel with Mod-f', async () => {
    const user = userEvent.setup()
    render(
      <CodeEditor
        value="const value = 1"
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
      />,
    )
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    editor.focus()
    await user.keyboard('{Control>}f{/Control}')
    expect(await screen.findByRole('textbox', { name: 'Find' })).toBeInTheDocument()
  })

  it('reports edited document text through onChange', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    render(
      <CodeEditor
        value="const value = 1"
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={onChange}
      />,
    )

    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    editor.focus()
    await user.keyboard('x')
    await waitFor(() => expect(onChange).toHaveBeenCalled())
    expect(onChange.mock.calls.at(-1)?.[0]).toContain('x')
  })
})

describe('CodeEditor test decorations', () => {
  it('shows a runnable gutter marker only at a known line and runs the default profile', async () => {
    const user = userEvent.setup()
    const onRunTest = vi.fn()
    const { container } = render(
      <CodeEditor
        value={'one\ntwo\nthree\nfour\nfive'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onRunTest={onRunTest}
        testDecorations={[
          decoration({ id: 'renders', label: 'renders', line: 2 }),
        ]}
      />,
    )
    await waitFor(() =>
      expect(container.querySelectorAll('.cm-test-gutter-marker')).toHaveLength(1),
    )
    expect(
      container
        .querySelector('.cm-test-gutter-marker')
        ?.getAttribute('data-test-line'),
    ).toBe('2')
    expect(
      container.querySelector('.cm-gutters')?.getAttribute('aria-hidden'),
    ).toBe('false')
    expect(
      container.querySelector('.cm-lineNumbers')?.getAttribute('aria-hidden'),
    ).toBe('true')

    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    editor.focus()
    const run = screen.getByRole('button', { name: 'Run renders, Not run' })
    expect(onRunTest).not.toHaveBeenCalled()
    await user.click(run)
    expect(onRunTest).toHaveBeenCalledTimes(1)
    expect(onRunTest).toHaveBeenCalledWith('renders', 'run')
    expect(editor).toHaveFocus()
  })

  it('offers Run/Watch/Coverage in the gutter menu, omits Debug and returns focus', async () => {
    const user = userEvent.setup()
    const onRunTest = vi.fn()
    render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onRunTest={onRunTest}
        testDecorations={[
          decoration({ id: 'renders', label: 'renders', line: 2 }),
        ]}
      />,
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Not run',
    })
    await waitFor(() =>
      expect(trigger).toBeInTheDocument(),
    )
    await user.click(trigger)
    const menu = await screen.findByRole('menu', {
      name: /Test actions for renders, Not run/,
    })
    expect(
      within(menu).queryByRole('menuitem', { name: /Debug/ }),
    ).not.toBeInTheDocument()
    const coverage = within(menu).getByRole('menuitem', {
      name: /Coverage renders/,
    })
    expect(coverage).toHaveAttribute('aria-disabled', 'true')
    expect(within(menu).getByText('no coverage tool')).toBeInTheDocument()
    const first = within(menu).getByRole('menuitem', { name: 'Run renders' })
    expect(first).toHaveFocus()
    await user.keyboard('{ArrowDown}')
    const watch = within(menu).getByRole('menuitem', { name: 'Watch renders' })
    expect(watch).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(trigger).toHaveFocus()

    await user.click(trigger)
    const opened = await screen.findByRole('menu')
    await user.click(
      within(opened).getByRole('menuitem', { name: 'Watch renders' }),
    )
    expect(onRunTest).toHaveBeenCalledWith('renders', 'watch')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(trigger).toHaveFocus()
  })

  it('aggregates several tests on one line into one control and menu', async () => {
    const user = userEvent.setup()
    const onRunTest = vi.fn()
    render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onRunTest={onRunTest}
        testDecorations={[
          decoration({ id: 'adds', label: 'adds', line: 2 }),
          decoration({
            id: 'subtracts',
            label: 'subtracts',
            line: 2,
            status: 'passed',
          }),
          decoration({
            id: 'report',
            label: 'report-only',
            line: 2,
            status: 'skipped',
            runnable: false,
          }),
        ]}
      />,
    )
    const aggregate = await screen.findByRole('button', {
      name: /Test actions for 3 test definitions at line 2/,
    })
    expect(
      screen.queryByRole('button', { name: 'Run adds, Not run' }),
    ).not.toBeInTheDocument()
    await user.click(aggregate)
    const menu = await screen.findByRole('menu', {
      name: /Test actions for 3 test definitions at line 2/,
    })
    await user.click(
      within(menu).getByRole('menuitem', { name: 'Run adds' }),
    )
    expect(onRunTest).toHaveBeenCalledWith('adds', 'run')
  })

  it('keeps located non-runnable items status-only and opens their failure detail', async () => {
    const user = userEvent.setup()
    const onOpenTest = vi.fn()
    const onRunTest = vi.fn()
    render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onRunTest={onRunTest}
        onOpenTest={onOpenTest}
        testDecorations={[
          decoration({
            id: 'report',
            label: 'report-only',
            line: 2,
            status: 'failed',
            runnable: false,
          }),
        ]}
      />,
    )
    expect(
      await screen.findByRole('img', {
        name: /report-only: Failed, not individually runnable/,
      }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: /Run report-only/ }),
    ).not.toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: /Test actions/ }),
    ).not.toBeInTheDocument()
    const chip = screen.getByRole('button', {
      name: 'Open failure for report-only',
    })
    await user.click(chip)
    expect(onOpenTest).toHaveBeenCalledWith('report')
    expect(onRunTest).not.toHaveBeenCalled()
  })

  it('adds inline failure decoration only for failed and errored lines', async () => {
    const user = userEvent.setup()
    const onOpenTest = vi.fn()
    const { container } = render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onOpenTest={onOpenTest}
        testDecorations={[
          decoration({
            id: 'fails',
            label: 'fails',
            line: 2,
            status: 'failed',
          }),
          decoration({
            id: 'report',
            label: 'report-only',
            line: 2,
            status: 'failed',
            runnable: false,
          }),
          decoration({
            id: 'passes',
            label: 'passes',
            line: 3,
            status: 'passed',
          }),
        ]}
      />,
    )
    await waitFor(() =>
      expect(container.querySelectorAll('.cm-test-failed-line')).toHaveLength(1),
    )
    const chips = container.querySelectorAll('.cm-test-failure-chip')
    expect(chips).toHaveLength(2)
    await user.click(
      screen.getByRole('button', { name: 'Open failure for fails' }),
    )
    await user.click(
      screen.getByRole('button', { name: 'Open failure for report-only' }),
    )
    expect(onOpenTest).toHaveBeenNthCalledWith(1, 'fails')
    expect(onOpenTest).toHaveBeenNthCalledWith(2, 'report')
  })

  it('updates markers through a compartment without recreating the editor or losing selection', async () => {
    const { container, rerender } = render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onRunTest={() => undefined}
        testDecorations={[
          decoration({ id: 'renders', label: 'renders', line: 2 }),
        ]}
      />,
    )
    await screen.findByRole('button', { name: 'Run renders, Not run' })
    const node = editorNode(container)
    const view = viewFor(container)
    act(() => {
      view.dispatch({ selection: { anchor: 5 } })
    })
    const selection = view.state.selection.main.head
    act(() => {
      view.dispatch({
        changes: { from: view.state.doc.length, insert: 'x' },
      })
    })
    expect(view.state.doc.toString()).toBe('one\ntwo\nthreex')
    rerender(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onRunTest={() => undefined}
        testDecorations={[
          decoration({
            id: 'renders',
            label: 'renders',
            line: 2,
            status: 'passed',
          }),
        ]}
      />,
    )
    await screen.findByRole('button', { name: 'Run renders, Passed' })
    expect(editorNode(container)).toBe(node)
    expect(viewFor(container)).toBe(view)
    expect(view.state.selection.main.head).toBe(selection)
    act(() => {
      expect(undo(view)).toBe(true)
    })
    expect(view.state.doc.toString()).toBe('one\ntwo\nthree')
  })

  it('keeps markers line-addressed when the document is edited and removes them on updates', async () => {
    const { container, rerender } = render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        testDecorations={[
          decoration({ id: 'renders', label: 'renders', line: 2 }),
        ]}
      />,
    )
    await screen.findByRole('button', { name: 'Run renders, Not run' })
    const view = viewFor(container)
    act(() => {
      view.dispatch({ changes: { from: 0, insert: 'zero\n' } })
    })
    expect(
      container
        .querySelector('.cm-test-gutter-marker')
        ?.getAttribute('data-test-line'),
    ).toBe('2')
    rerender(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        testDecorations={[]}
      />,
    )
    await waitFor(() =>
      expect(
        container.querySelector('.cm-test-gutter-marker'),
      ).toBeNull(),
    )
  })

  it('reveals a known line/column, clamps, and handles each reveal token once', async () => {
    const onRevealHandled = vi.fn()
    const { container, rerender } = render(
      <CodeEditor
        value={'one\ntwo three\nfour'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        reveal={{ line: 2, column: 5, token: 1 }}
        onRevealHandled={onRevealHandled}
      />,
    )
    await waitFor(() => expect(onRevealHandled).toHaveBeenCalledTimes(1))
    const view = viewFor(container)
    expect(view.state.sliceDoc(
      view.state.selection.main.from,
      view.state.selection.main.to,
    )).toBe('three')

    rerender(
      <CodeEditor
        value={'one\ntwo three\nfour'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        reveal={{ line: 2, column: 5, token: 1 }}
        onRevealHandled={onRevealHandled}
      />,
    )
    expect(onRevealHandled).toHaveBeenCalledTimes(1)

    rerender(
      <CodeEditor
        value={'one\ntwo three\nfour'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        reveal={{ line: 99, token: 2 }}
        onRevealHandled={onRevealHandled}
      />,
    )
    await waitFor(() => expect(onRevealHandled).toHaveBeenCalledTimes(2))
    expect(view.state.selection.main.from).toBe(14)
    expect(view.state.selection.main.to).toBe(18)

    rerender(
      <CodeEditor
        value={'one\ntwo three\nfour'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        reveal={{ line: 0, token: 3 }}
        onRevealHandled={onRevealHandled}
      />,
    )
    expect(onRevealHandled).toHaveBeenCalledTimes(2)
  })

  it('reports cursor line changes and never runs a test on mount', async () => {
    const onCursorLineChange = vi.fn()
    const onRunTest = vi.fn()
    const { container } = render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        onCursorLineChange={onCursorLineChange}
        onRunTest={onRunTest}
        testDecorations={[
          decoration({ id: 'renders', label: 'renders', line: 2 }),
        ]}
      />,
    )
    await waitFor(() =>
      expect(onCursorLineChange).toHaveBeenCalledWith(1),
    )
    const view = viewFor(container)
    act(() => {
      view.dispatch({
        selection: { anchor: view.state.doc.line(3).from },
      })
    })
    await waitFor(() =>
      expect(onCursorLineChange).toHaveBeenLastCalledWith(3),
    )
    expect(onRunTest).not.toHaveBeenCalled()
  })

  it('opens test actions from the editor context menu at the cursor line', async () => {
    const { container } = render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        testDecorations={[
          decoration({ id: 'renders', label: 'renders', line: 2 }),
        ]}
      />,
    )
    await screen.findByRole('button', { name: 'Run renders, Not run' })
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    const view = viewFor(container)
    act(() => {
      view.dispatch({
        selection: { anchor: view.state.doc.line(2).from },
      })
    })
    fireEvent.contextMenu(editor)
    expect(
      await screen.findByRole('menu', {
        name: /Test actions for renders, Not run/,
      }),
    ).toBeInTheDocument()
  })

  it('exposes the test actions at the cursor line from the keyboard', async () => {
    const user = userEvent.setup()
    const { container } = render(
      <CodeEditor
        value={'one\ntwo\nthree'}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        testDecorations={[
          decoration({ id: 'renders', label: 'renders', line: 2 }),
        ]}
      />,
    )
    await screen.findByRole('button', { name: 'Run renders, Not run' })
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    editor.focus()
    const view = viewFor(container)
    act(() => {
      view.dispatch({
        selection: { anchor: view.state.doc.line(2).from },
      })
    })
    await user.keyboard('{Shift>}{F10}{/Shift}')
    expect(
      await screen.findByRole('menu', {
        name: /Test actions for renders, Not run/,
      }),
    ).toBeInTheDocument()
  })
})
