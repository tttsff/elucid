import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { CodeEditor } from './CodeEditor'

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
