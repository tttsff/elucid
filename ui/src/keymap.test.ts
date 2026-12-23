import { describe, expect, it } from 'vitest'
import {
  COMMAND_LABELS,
  STANDARD_KEYMAP,
  bindingMatches,
  normalizeKeyEvent,
  assignBinding,
  findCommandForKey,
  isEditableTarget,
  keymapConflicts,
} from './keymap'

describe('keymap', () => {
  it('normalizes macOS and Linux modifiers and symbols', () => {
    expect(
      normalizeKeyEvent(
        new KeyboardEvent('keydown', { key: 'k', ctrlKey: true }),
        false,
      ),
    ).toBe('Mod+K')
    expect(
      normalizeKeyEvent(
        new KeyboardEvent('keydown', { key: 'k', metaKey: true }),
        true,
      ),
    ).toBe('Mod+K')
    expect(
      normalizeKeyEvent(
        new KeyboardEvent('keydown', { key: '?', shiftKey: true }),
        false,
      ),
    ).toBe('?')
    expect(
      normalizeKeyEvent(new KeyboardEvent('keydown', { key: ' ' }), false),
    ).toBe('Space')
  })

  it('matches the leader and standard bindings and can be remapped', () => {
    const map = { ...STANDARD_KEYMAP }
    expect(bindingMatches(map['search.open'], 'Mod+K')).toBe(true)
    expect(bindingMatches(map['search.open'], 'f')).toBe(false)
    expect(findCommandForKey(map, 'f')).toBeNull()
    expect(findCommandForKey(map, 'Space F')).toBe('search.open')
    expect(bindingMatches(map['ai.open'], 'Space A')).toBe(true)
    expect(findCommandForKey(map, 'Mod+P')).toBe('quickopen.open')
    expect(bindingMatches(map['ai.open'], 'a')).toBe(false)
    const next = assignBinding(map, 'search.open', 'Mod+Shift+F')
    expect(next['search.open']).toBe('Mod+Shift+F')
    expect(findCommandForKey(next, 'Mod+Shift+F')).toBe('search.open')
    expect(bindingMatches(next['search.open'], 'f')).toBe(false)
  })

  it('registers the test commands with empty default bindings', () => {
    const ids = [
      'test.show',
      'test.runAll',
      'test.runFile',
      'test.rerunFailed',
      'test.stop',
      'test.runAtCursor',
    ]
    for (const id of ids) {
      expect(STANDARD_KEYMAP[id]).toBe('')
      expect(COMMAND_LABELS[id]).toBeTruthy()
    }
    expect(COMMAND_LABELS['test.show']).toBe('Show Tests')
    expect(COMMAND_LABELS['test.runAtCursor']).toBe('Run test at cursor')
  })

  it('treats form fields and contenteditable as Insert mode', () => {
    const input = document.createElement('input')
    const div = document.createElement('div')
    div.setAttribute('contenteditable', 'true')
    expect(isEditableTarget(input)).toBe(true)
    expect(isEditableTarget(div)).toBe(true)
    expect(isEditableTarget(document.createElement('button'))).toBe(false)
    expect(isEditableTarget(null)).toBe(false)
    const host = document.createElement('div')
    document.body.appendChild(host)
    const shadow = host.attachShadow({ mode: 'open' })
    const shadowInput = document.createElement('input')
    shadow.appendChild(shadowInput)
    shadowInput.focus()
    expect(isEditableTarget(host)).toBe(true)
    host.remove()
  })
})

describe('keymap conflicts', () => {
  it('reports bindings shared by commands', () => {
    expect(keymapConflicts(STANDARD_KEYMAP)).toEqual([])
    const conflicts = keymapConflicts({
      ...STANDARD_KEYMAP,
      'theme.cycle': 'Mod+K',
    })
    expect(conflicts).toHaveLength(1)
    expect(conflicts[0].binding).toBe('mod+k')
    expect(conflicts[0].commands.sort()).toEqual(['search.open', 'theme.cycle'])
  })
})
