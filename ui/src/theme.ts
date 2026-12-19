export type Theme = 'dark' | 'light' | 'contrast'

const STORAGE_KEY = 'engine.theme.v1'

export function loadTheme(): Theme {
  try {
    const stored = window.localStorage.getItem(STORAGE_KEY)
    if (stored === 'dark' || stored === 'light' || stored === 'contrast') {
      return stored
    }
  } catch {
    // Fall through to the default theme.
  }
  return 'dark'
}

export function cycleTheme(theme: Theme): Theme {
  return theme === 'dark' ? 'light' : theme === 'light' ? 'contrast' : 'dark'
}

export function applyTheme(theme: Theme): void {
  const root = document.documentElement
  root.dataset.theme = theme
  root.classList.toggle('dark', theme !== 'light')
  root.style.colorScheme = theme === 'light' ? 'light' : 'dark'
}

export function saveTheme(theme: Theme): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, theme)
  } catch {
    // The theme still applies for this session.
  }
}

export function themeLabel(theme: Theme): string {
  return theme === 'dark' ? 'Dark' : theme === 'light' ? 'Light' : 'High contrast'
}
