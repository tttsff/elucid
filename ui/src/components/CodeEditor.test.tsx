import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import { undo } from '@codemirror/commands'
import { EditorView } from '@codemirror/view'
import type { TestProfile } from '../types'
import { CodeEditor, type CodeEditorProps } from './CodeEditor'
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

function editor(
  testDecorations: TestEditorDecoration[],
  extra: Partial<CodeEditorProps> = {},
) {
  return (
    <CodeEditor
      value={'one\ntwo\nthree'}
      language="typescript"
      path="src/app.ts"
      theme="dark"
      ariaLabel="Editing src/app.ts"
      onChange={() => undefined}
      testDecorations={testDecorations}
      {...extra}
    />
  )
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
    // Disabled Coverage is skipped while roving, including on wrap-around.
    await user.keyboard('{ArrowDown}')
    expect(first).toHaveFocus()
    await user.keyboard('{End}')
    expect(watch).toHaveFocus()
    await user.keyboard('{Home}')
    expect(first).toHaveFocus()
    await user.keyboard('{ArrowUp}')
    expect(watch).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(trigger).toHaveFocus()

    await user.click(trigger)
    const opened = await screen.findByRole('menu')
    const disabledCoverage = within(opened).getByRole('menuitem', {
      name: /Coverage renders/,
    })
    await user.click(disabledCoverage)
    expect(screen.getByRole('menu')).toBeInTheDocument()
    expect(onRunTest).not.toHaveBeenCalled()
    await user.click(
      within(opened).getByRole('menuitem', { name: 'Watch renders' }),
    )
    expect(onRunTest).toHaveBeenCalledWith('renders', 'watch')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(trigger).toHaveFocus()
  })

  it('closes the gutter menu on Tab', async () => {
    const user = userEvent.setup()
    render(
      editor([decoration({ id: 'renders', label: 'renders', line: 2 })]),
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Not run',
    })
    await user.click(trigger)
    await screen.findByRole('menu')
    await user.keyboard('{Tab}')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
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

  it('keeps keyboard focus on a gutter Run control across status updates', async () => {
    const { rerender } = render(
      editor([
        decoration({ id: 'renders', label: 'renders', line: 2 }),
      ]),
    )
    const run = await screen.findByRole('button', {
      name: 'Run renders, Not run',
    })
    run.focus()
    expect(run).toHaveFocus()
    rerender(
      editor([
        decoration({
          id: 'renders',
          label: 'renders',
          line: 2,
          status: 'queued',
        }),
      ]),
    )
    const updated = await screen.findByRole('button', {
      name: 'Run renders, Queued',
    })
    await waitFor(() => expect(updated).toHaveFocus())
  })

  it('keeps keyboard focus on a failure chip when its line widget is rebuilt', async () => {
    const { rerender } = render(
      editor([
        decoration({
          id: 'fails',
          label: 'fails',
          line: 2,
          status: 'failed',
        }),
      ]),
    )
    const chip = await screen.findByRole('button', {
      name: 'Open failure for fails',
    })
    chip.focus()
    expect(chip).toHaveFocus()
    rerender(
      editor([
        decoration({
          id: 'fails',
          label: 'fails',
          line: 2,
          status: 'failed',
        }),
        decoration({
          id: 'second',
          label: 'second',
          line: 2,
          status: 'failed',
        }),
      ]),
    )
    const updated = await screen.findByRole('button', {
      name: 'Open failure for fails',
    })
    await waitFor(() => expect(updated).toHaveFocus())
  })

  it('restores a failure chip to the same line when labels repeat', async () => {
    const { container, rerender } = render(
      editor([
        decoration({
          id: 'first',
          label: 'same',
          line: 2,
          status: 'failed',
        }),
        decoration({
          id: 'second',
          label: 'same',
          line: 3,
          status: 'failed',
        }),
      ]),
    )
    const line3Widget = container.querySelector(
      '.cm-test-failure-widget[data-test-line="3"]',
    ) as HTMLElement
    const line3Chip = within(line3Widget).getByRole('button', {
      name: 'Open failure for same',
    })
    line3Chip.focus()
    expect(line3Chip).toHaveFocus()

    rerender(
      editor([
        decoration({
          id: 'first',
          label: 'same',
          line: 2,
          status: 'failed',
        }),
        decoration({
          id: 'second',
          label: 'same',
          line: 3,
          status: 'failed',
        }),
        decoration({
          id: 'third',
          label: 'third',
          line: 3,
          status: 'failed',
        }),
      ]),
    )
    const updatedWidget = container.querySelector(
      '.cm-test-failure-widget[data-test-line="3"]',
    ) as HTMLElement
    const updatedChip = within(updatedWidget).getByRole('button', {
      name: 'Open failure for same',
    })
    await waitFor(() => expect(updatedChip).toHaveFocus())
  })

  it('keeps keyboard focus on a gutter menu trigger across status updates', async () => {
    const { rerender } = render(
      editor([
        decoration({ id: 'renders', label: 'renders', line: 2 }),
      ]),
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Not run',
    })
    trigger.focus()
    expect(trigger).toHaveFocus()
    rerender(
      editor([
        decoration({
          id: 'renders',
          label: 'renders',
          line: 2,
          status: 'running',
        }),
      ]),
    )
    const updated = await screen.findByRole('button', {
      name: 'Test actions for renders, Running',
    })
    await waitFor(() => expect(updated).toHaveFocus())
  })

  it('keeps keyboard focus on an aggregate gutter control across status updates', async () => {
    const { rerender } = render(
      editor([
        decoration({ id: 'adds', label: 'adds', line: 2 }),
        decoration({ id: 'subtracts', label: 'subtracts', line: 2 }),
      ]),
    )
    const aggregate = await screen.findByRole('button', {
      name: /Test actions for 2 test definitions at line 2/,
    })
    aggregate.focus()
    expect(aggregate).toHaveFocus()
    rerender(
      editor([
        decoration({
          id: 'adds',
          label: 'adds',
          line: 2,
          status: 'queued',
        }),
        decoration({ id: 'subtracts', label: 'subtracts', line: 2 }),
      ]),
    )
    const updated = await screen.findByRole('button', {
      name: /Test actions for 2 test definitions at line 2/,
    })
    await waitFor(() => expect(updated).toHaveFocus())
  })

  it('returns focus to the rebuilt trigger after a gutter menu action', async () => {
    const user = userEvent.setup()
    const onRunTest = vi.fn()
    const { rerender } = render(
      editor(
        [decoration({ id: 'renders', label: 'renders', line: 2 })],
        { onRunTest },
      ),
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Not run',
    })
    await user.click(trigger)
    const menu = await screen.findByRole('menu', {
      name: /Test actions for renders, Not run/,
    })
    await user.click(
      within(menu).getByRole('menuitem', { name: 'Run renders' }),
    )
    expect(onRunTest).toHaveBeenCalledWith('renders', 'run')
    expect(trigger).toHaveFocus()

    rerender(
      editor(
        [
          decoration({
            id: 'renders',
            label: 'renders',
            line: 2,
            status: 'queued',
          }),
        ],
        { onRunTest },
      ),
    )
    const updatedTrigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Queued',
    })
    await waitFor(() => expect(updatedTrigger).toHaveFocus())
  })

  it('keeps an open menu across a background marker update and returns focus to the replacement', async () => {
    const user = userEvent.setup()
    const { rerender } = render(
      editor([
        decoration({ id: 'renders', label: 'renders', line: 2 }),
      ]),
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Not run',
    })
    await user.click(trigger)
    expect(
      await screen.findByRole('menu', {
        name: /Test actions for renders, Not run/,
      }),
    ).toBeInTheDocument()

    rerender(
      editor([
        decoration({
          id: 'renders',
          label: 'renders',
          line: 2,
          status: 'running',
        }),
      ]),
    )
    const updatedTrigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Running',
    })
    expect(screen.getByRole('menu')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(screen.queryByRole('menu')).not.toBeInTheDocument(),
    )
    await waitFor(() => expect(updatedTrigger).toHaveFocus())
  })

  it('moves focus to the editor when the focused marker disappears', async () => {
    const { rerender } = render(
      editor([
        decoration({ id: 'renders', label: 'renders', line: 2 }),
      ]),
    )
    const run = await screen.findByRole('button', {
      name: 'Run renders, Not run',
    })
    run.focus()
    expect(run).toHaveFocus()
    rerender(editor([]))
    const editorBox = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await waitFor(() => expect(editorBox).toHaveFocus())
  })

  it('dismisses an open gutter menu when another gutter control is activated without dropping focus', async () => {
    const user = userEvent.setup()
    const onRunTest = vi.fn()
    const { rerender } = render(
      editor(
        [
          decoration({ id: 'first', label: 'first', line: 1 }),
          decoration({ id: 'second', label: 'second', line: 2 }),
        ],
        { onRunTest },
      ),
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for first, Not run',
    })
    await user.click(trigger)
    expect(
      await screen.findByRole('menu', { name: /Test actions for first/ }),
    ).toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: 'Run second, Not run' }),
    )
    expect(onRunTest).toHaveBeenCalledWith('second', 'run')
    await waitFor(() =>
      expect(screen.queryByRole('menu')).not.toBeInTheDocument(),
    )
    await waitFor(() => expect(trigger).toHaveFocus())

    rerender(
      editor(
        [
          decoration({ id: 'first', label: 'first', line: 1 }),
          decoration({
            id: 'second',
            label: 'second',
            line: 2,
            status: 'running',
          }),
        ],
        { onRunTest },
      ),
    )
    const updatedTrigger = await screen.findByRole('button', {
      name: 'Test actions for first, Not run',
    })
    await waitFor(() => expect(updatedTrigger).toHaveFocus())
  })

  it('renders located non-runnable suites and tests as one status-only aggregate and skips out-of-document lines', async () => {
    const { container } = render(
      editor([
        decoration({
          id: 'suite',
          label: 'suite',
          line: 2,
          runnable: false,
          status: 'passed',
        }),
        decoration({
          id: 'test',
          label: 'test',
          line: 2,
          runnable: false,
          status: 'failed',
        }),
        decoration({ id: 'beyond', label: 'beyond', line: 9 }),
      ]),
    )
    expect(
      await screen.findByRole('img', {
        name: '2 test definitions at line 2: suite: Passed, not individually runnable; test: Failed, not individually runnable',
      }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: /Test actions/ }),
    ).not.toBeInTheDocument()
    expect(
      container.querySelector(
        '.cm-test-gutter-marker[data-test-line="9"]',
      ),
    ).toBeNull()
    expect(
      screen.getByRole('button', { name: 'Open failure for test' }),
    ).toBeInTheDocument()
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

  it('reveals a known line/column with focus and re-scrolls on a fresh token', async () => {
    const scrollIntoView = vi.spyOn(EditorView, 'scrollIntoView')
    const onRevealHandled = vi.fn()
    const props = (reveal: NonNullable<CodeEditorProps['reveal']>) =>
      editor([], {
        value: 'one\ntwo three\nfour',
        reveal,
        onRevealHandled,
      })
    const { container, rerender } = render(
      props({ line: 2, column: 5, token: 1 }),
    )
    await waitFor(() => expect(onRevealHandled).toHaveBeenCalledTimes(1))
    const view = viewFor(container)
    const editorBox = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    expect(
      view.state.sliceDoc(
        view.state.selection.main.from,
        view.state.selection.main.to,
      ),
    ).toBe('three')
    expect(editorBox).toHaveFocus()
    expect(scrollIntoView).toHaveBeenCalledWith(8, { y: 'center' })
    const initialScrolls = scrollIntoView.mock.calls.length

    rerender(props({ line: 2, column: 5, token: 1 }))
    expect(onRevealHandled).toHaveBeenCalledTimes(1)
    expect(scrollIntoView.mock.calls.length).toBe(initialScrolls)

    act(() => {
      view.dispatch({ selection: { anchor: view.state.doc.line(3).from } })
    })
    expect(view.state.selection.main.from).toBe(14)

    rerender(props({ line: 2, column: 5, token: 2 }))
    await waitFor(() => expect(onRevealHandled).toHaveBeenCalledTimes(2))
    expect(view.state.selection.main.from).toBe(8)
    expect(view.state.selection.main.to).toBe(13)
    expect(scrollIntoView.mock.calls.length).toBeGreaterThan(initialScrolls)
    expect(scrollIntoView.mock.calls.at(-1)).toEqual([
      8,
      { y: 'center' },
    ])
    expect(editorBox).toHaveFocus()

    rerender(props({ line: 99, token: 3 }))
    await waitFor(() => expect(onRevealHandled).toHaveBeenCalledTimes(3))
    expect(view.state.selection.main.from).toBe(14)
    expect(view.state.selection.main.to).toBe(18)

    rerender(props({ line: 0, token: 4 }))
    expect(onRevealHandled).toHaveBeenCalledTimes(3)
    expect(view.state.selection.main.from).toBe(14)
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

  it('opens the gutter menu from a right-click context menu', async () => {
    render(
      editor([decoration({ id: 'renders', label: 'renders', line: 1 })]),
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Not run',
    })
    fireEvent.contextMenu(trigger)
    expect(
      await screen.findByRole('menu', {
        name: /Test actions for renders, Not run/,
      }),
    ).toBeInTheDocument()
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

  it('has no axe violations with a decorated gutter, failure chip and open menu', async () => {
    const user = userEvent.setup()
    render(
      editor([
        decoration({
          id: 'renders',
          label: 'renders',
          line: 2,
          status: 'failed',
        }),
        decoration({
          id: 'passes',
          label: 'passes',
          line: 3,
          status: 'passed',
        }),
      ]),
    )
    const trigger = await screen.findByRole('button', {
      name: 'Test actions for renders, Failed',
    })
    await user.click(trigger)
    await screen.findByRole('menu')
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(results.violations).toEqual([])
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

describe('CodeEditor inline suggestions', () => {
  function typeInto(view: EditorView, text: string) {
    const head = view.state.selection.main.head
    view.dispatch({
      changes: { from: head, insert: text },
      selection: { anchor: head + text.length },
      userEvent: 'input.type',
    })
  }

  it('shows ghost text, accepts it with Tab and leaves other keys alone', async () => {
    const onChange = vi.fn()
    const doc = 'const total = '
    const { container, rerender } = render(
      <CodeEditor
        value={doc}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={onChange}
        inlineCompletion
        inlineSuggestion={{ from: doc.length, text: 'price * count', doc }}
      />,
    )
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await waitFor(() =>
      expect(
        container.querySelector('.cm-inline-suggestion')?.textContent,
      ).toContain('price * count'),
    )
    const view = viewFor(container)
    act(() => {
      view.dispatch({ selection: { anchor: doc.length } })
      view.focus()
    })
    fireEvent.keyDown(view.contentDOM, { key: 'Tab', keyCode: 9 })
    await waitFor(() =>
      expect(onChange.mock.calls.at(-1)?.[0]).toBe('const total = price * count'),
    )
    expect(container.querySelector('.cm-inline-suggestion')).toBeNull()

    // Typing something else dismisses the suggestion without inserting it.
    rerender(
      <CodeEditor
        value="const total = price * count"
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={onChange}
        inlineCompletion
        inlineSuggestion={{
          from: 'const total = price * count'.length,
          text: ' + tax',
          doc: 'const total = price * count',
        }}
      />,
    )
    await waitFor(() =>
      expect(container.querySelector('.cm-inline-suggestion')).not.toBeNull(),
    )
    act(() => typeInto(viewFor(container), ';'))
    await waitFor(() =>
      expect(container.querySelector('.cm-inline-suggestion')).toBeNull(),
    )
    expect(onChange.mock.calls.at(-1)?.[0]).toBe('const total = price * count;')
  })

  it('keeps the rest of the suggestion while the typed characters match it', async () => {
    const doc = 'let a = '
    const { container } = render(
      <CodeEditor
        value={doc}
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        inlineCompletion
        inlineSuggestion={{ from: doc.length, text: 'total', doc }}
      />,
    )
    await waitFor(() =>
      expect(container.querySelector('.cm-inline-suggestion')).not.toBeNull(),
    )
    act(() => {
      viewFor(container).dispatch({ selection: { anchor: doc.length } })
      typeInto(viewFor(container), 'to')
    })
    await waitFor(() =>
      expect(
        container.querySelector('.cm-inline-suggestion')?.textContent,
      ).toContain('tal'),
    )
  })

  it('reports typed edits for suggestions and ignores programmatic changes', async () => {
    const user = userEvent.setup()
    const onInlineEdit = vi.fn()
    render(
      <CodeEditor
        value="let a ="
        language="typescript"
        path="src/app.ts"
        theme="dark"
        ariaLabel="Editing src/app.ts"
        onChange={() => undefined}
        inlineCompletion
        onInlineEdit={onInlineEdit}
      />,
    )
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    const view = viewFor(document.body)
    act(() => {
      view.dispatch({ selection: { anchor: 7 } })
      typeInto(view, 'x')
    })
    await waitFor(() => expect(onInlineEdit).toHaveBeenCalled())
    expect(onInlineEdit.mock.calls.at(-1)?.[0]).toEqual({ doc: 'let a =x', head: 8 })
    onInlineEdit.mockClear()
    // Accepting a suggestion is not a new edit to ask about.
    act(() => {
      view.dispatch({
        changes: { from: 8, insert: 'y' },
        selection: { anchor: 9 },
        userEvent: 'input.complete',
      })
    })
    expect(onInlineEdit).not.toHaveBeenCalled()
  })
})
