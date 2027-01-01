export type EditorSettings = {
  completion: boolean
  inlineCompletion: boolean
  formatOnSave: boolean
  autoSave: boolean
}

const STORAGE_KEY = 'engine.editorSettings.v1'

export const DEFAULT_EDITOR_SETTINGS: EditorSettings = {
  completion: true,
  inlineCompletion: false,
  formatOnSave: false,
  autoSave: false,
}

export function loadEditorSettings(): EditorSettings {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return { ...DEFAULT_EDITOR_SETTINGS }
    const parsed = JSON.parse(raw) as Partial<EditorSettings>
    return {
      completion:
        typeof parsed.completion === 'boolean'
          ? parsed.completion
          : DEFAULT_EDITOR_SETTINGS.completion,
      inlineCompletion:
        typeof parsed.inlineCompletion === 'boolean'
          ? parsed.inlineCompletion
          : DEFAULT_EDITOR_SETTINGS.inlineCompletion,
      formatOnSave:
        typeof parsed.formatOnSave === 'boolean'
          ? parsed.formatOnSave
          : DEFAULT_EDITOR_SETTINGS.formatOnSave,
      autoSave:
        typeof parsed.autoSave === 'boolean'
          ? parsed.autoSave
          : DEFAULT_EDITOR_SETTINGS.autoSave,
    }
  } catch {
    return { ...DEFAULT_EDITOR_SETTINGS }
  }
}

export function saveEditorSettings(settings: EditorSettings): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(settings))
  } catch {
    // Keep the in-memory settings when storage is unavailable.
  }
}

export function resetEditorSettings(): EditorSettings {
  const settings = { ...DEFAULT_EDITOR_SETTINGS }
  saveEditorSettings(settings)
  return settings
}
