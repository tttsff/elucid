import { beforeEach, describe, expect, it } from 'vitest'
import {
  DEFAULT_EDITOR_SETTINGS,
  loadEditorSettings,
  resetEditorSettings,
  saveEditorSettings,
} from './editorSettings'

describe('editor settings', () => {
  beforeEach(() => window.localStorage.clear())

  it('persists and resets editor settings', () => {
    expect(loadEditorSettings()).toEqual(DEFAULT_EDITOR_SETTINGS)
    const settings = {
      completion: false,
      inlineCompletion: true,
      formatOnSave: true,
      autoSave: true,
    }
    saveEditorSettings(settings)
    expect(loadEditorSettings()).toEqual(settings)
    expect(resetEditorSettings()).toEqual(DEFAULT_EDITOR_SETTINGS)
    expect(loadEditorSettings()).toEqual(DEFAULT_EDITOR_SETTINGS)
  })
})
