import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { editorLspClient } from '../lspClient'
import { SymbolQuickOpen } from './SymbolQuickOpen'

describe('SymbolQuickOpen', () => {
  it('reveals an LSP symbol location', async () => {
    vi.spyOn(editorLspClient, 'requestLsp').mockResolvedValue([
      {
        name: 'foo',
        location: {
          uri: 'file:///repo/a.ts',
          range: { start: { line: 2, character: 3 } },
        },
      },
    ])
    const onReveal = vi.fn()
    const onClose = vi.fn()
    render(
      <SymbolQuickOpen
        projectRoot="/repo"
        serverId="typescript"
        onClose={onClose}
        onReveal={onReveal}
      />,
    )
    const option = await screen.findByRole('option', { name: /foo/ })
    await userEvent.click(option)
    await waitFor(() => expect(onReveal).toHaveBeenCalledWith('a.ts', 3, 4))
    expect(onClose).toHaveBeenCalled()
  })
})
