import { useId } from 'react'
import type { SkillUserChoice } from '../types'

export type SkillPickerProps = {
  choices: SkillUserChoice[]
  selected: string[]
  onChange: (selected: string[]) => void
  disabled?: boolean
  master: boolean
}

export function SkillPicker({
  choices,
  selected,
  onChange,
  disabled = false,
  master,
}: SkillPickerProps) {
  const id = useId()
  if (!master) return null
  const available = choices.filter((choice) => !selected.includes(choice.key))
  const selectedChoices = selected
    .map((key) => choices.find((choice) => choice.key === key))
    .filter((choice): choice is SkillUserChoice => choice !== undefined)

  return (
    <div className="skill-picker" role="group" aria-label="Skill activations">
      <label htmlFor={id}>Skills</label>
      <select
        id={id}
        value=""
        disabled={disabled || available.length === 0}
        onChange={(event) => {
          const key = event.target.value
          if (key) onChange([...selected, key])
          event.currentTarget.value = ''
        }}
      >
        <option value="">
          {available.length === 0 ? 'No skills available' : 'Add skill…'}
        </option>
        {available.map((choice) => (
          <option key={choice.key} value={choice.key}>
            {choice.name}
          </option>
        ))}
      </select>
      {selectedChoices.length > 0 ? (
        <div className="skill-picker-chips" aria-label="Selected skills">
          {selectedChoices.map((choice) => (
            <span className="skill-chip" key={choice.key}>
              <span>{choice.name}</span>
              <button
                type="button"
                aria-label={`Remove ${choice.name}`}
                disabled={disabled}
                onClick={() =>
                  onChange(selected.filter((key) => key !== choice.key))
                }
              >
                ×
              </button>
            </span>
          ))}
        </div>
      ) : null}
    </div>
  )
}
