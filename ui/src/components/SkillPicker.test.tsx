import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { SkillPicker } from './SkillPicker'

const choices = [
  { key: 'sk_one', name: 'One', scope: 'user_native' as const },
  { key: 'sk_two', name: 'Two', scope: 'user_native' as const },
]

describe('SkillPicker', () => {
  it('adds and removes effective user choices', async () => {
    const onChange = vi.fn()
    const user = userEvent.setup()
    render(
      <SkillPicker
        choices={choices}
        selected={['sk_one']}
        onChange={onChange}
        master
      />,
    )
    await user.selectOptions(screen.getByLabelText('Skills'), 'sk_two')
    expect(onChange).toHaveBeenCalledWith(['sk_one', 'sk_two'])
    await user.click(screen.getByRole('button', { name: 'Remove One' }))
    expect(onChange).toHaveBeenCalledWith([])
  })

  it('hides the picker when master exposure is off', () => {
    const { container } = render(
      <SkillPicker choices={choices} selected={[]} onChange={vi.fn()} master={false} />,
    )
    expect(container).toBeEmptyDOMElement()
  })
})
