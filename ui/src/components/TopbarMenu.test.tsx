import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { TopbarMenu } from './TopbarMenu'

function setup() {
  const onModels = vi.fn()
  const onData = vi.fn()
  render(
    <div>
      <button type="button">Outside</button>
      <TopbarMenu
        label="Tools and settings"
        icon={<span aria-hidden="true">*</span>}
        items={[
          {
            id: 'models',
            label: 'Models & AI',
            icon: <span aria-hidden="true">1</span>,
            hint: 'Alt+M',
            onSelect: onModels,
          },
          {
            id: 'data',
            label: 'Data & diagnostics',
            icon: <span aria-hidden="true">2</span>,
            onSelect: onData,
          },
        ]}
      />
    </div>,
  )
  return { onModels, onData }
}

describe('TopbarMenu', () => {
  it('opens a labelled menu and runs the chosen item', async () => {
    const user = userEvent.setup()
    const { onData, onModels } = setup()
    const trigger = screen.getByRole('button', { name: 'Tools and settings' })
    expect(trigger).toHaveAttribute('aria-haspopup', 'menu')
    expect(trigger).toHaveAttribute('aria-expanded', 'false')

    await user.click(trigger)
    const menu = screen.getByRole('menu', { name: 'Tools and settings' })
    expect(menu).toBeInTheDocument()
    expect(trigger).toHaveAttribute('aria-expanded', 'true')
    expect(
      screen.getAllByRole('menuitem').map((item) => item.textContent),
    ).toEqual(['1Models & AIAlt+M', '2Data & diagnostics'])
    expect(screen.getByRole('menuitem', { name: /Models & AI/ })).toHaveFocus()

    await user.click(
      screen.getByRole('menuitem', { name: 'Data & diagnostics' }),
    )
    expect(onData).toHaveBeenCalledTimes(1)
    expect(onModels).not.toHaveBeenCalled()
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
  })

  it('closes on Escape and returns focus to the trigger', async () => {
    const user = userEvent.setup()
    setup()
    const trigger = screen.getByRole('button', { name: 'Tools and settings' })
    await user.click(trigger)
    expect(screen.getByRole('menu')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(trigger).toHaveFocus()
  })

  it('moves between items with the arrow keys and closes on outside click', async () => {
    const user = userEvent.setup()
    setup()
    const trigger = screen.getByRole('button', { name: 'Tools and settings' })
    await user.click(trigger)
    await user.keyboard('{ArrowDown}')
    expect(
      screen.getByRole('menuitem', { name: 'Data & diagnostics' }),
    ).toHaveFocus()
    await user.keyboard('{ArrowDown}')
    expect(screen.getByRole('menuitem', { name: /Models & AI/ })).toHaveFocus()
    await user.keyboard('{ArrowUp}')
    expect(
      screen.getByRole('menuitem', { name: 'Data & diagnostics' }),
    ).toHaveFocus()

    await user.click(screen.getByRole('button', { name: 'Outside' }))
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
  })
})
