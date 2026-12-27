import { useCallback, useState } from 'react'
import { terminalScrollback } from './title'

export type TerminalSettings = {
  shellIntegration: boolean
  scrollback?: number
}

export const TERMINAL_SETTINGS_STORAGE_KEY = 'engine.terminal.settings.v1'

export const DEFAULT_TERMINAL_SETTINGS: TerminalSettings = {
  shellIntegration: true,
}

export function loadTerminalSettings(): TerminalSettings {
  try {
    const raw = window.localStorage.getItem(TERMINAL_SETTINGS_STORAGE_KEY)
    if (!raw) return { ...DEFAULT_TERMINAL_SETTINGS }
    const stored = JSON.parse(raw) as unknown
    if (!stored || typeof stored !== 'object') {
      return { ...DEFAULT_TERMINAL_SETTINGS }
    }
    const record = stored as Record<string, unknown>
    if (typeof record.shellIntegration === 'boolean') {
      return {
        shellIntegration: record.shellIntegration,
        ...(record.scrollback === undefined
          ? {}
          : { scrollback: terminalScrollback(record.scrollback) }),
      }
    }
    return { ...DEFAULT_TERMINAL_SETTINGS }
  } catch {
    // A corrupt or unavailable value falls back to the default.
  }
  return { ...DEFAULT_TERMINAL_SETTINGS }
}

export function saveTerminalSettings(settings: TerminalSettings): void {
  try {
    window.localStorage.setItem(
      TERMINAL_SETTINGS_STORAGE_KEY,
      JSON.stringify({
        shellIntegration: settings.shellIntegration,
        ...(settings.scrollback === undefined
          ? {}
          : { scrollback: terminalScrollback(settings.scrollback) }),
      }),
    )
  } catch {
    // The setting still applies for this session when storage fails.
  }
}

export function useTerminalSettings(): {
  settings: TerminalSettings
  setShellIntegration(value: boolean): void
  setScrollback(value: number): void
} {
  const [settings, setSettings] = useState<TerminalSettings>(() =>
    loadTerminalSettings(),
  )

  const setShellIntegration = useCallback(
    (value: boolean) => {
      const next: TerminalSettings = { ...settings, shellIntegration: value }
      setSettings(next)
      saveTerminalSettings(next)
    },
    [settings],
  )

  const setScrollback = useCallback(
    (value: number) => {
      const next: TerminalSettings = {
        ...settings,
        scrollback: terminalScrollback(value),
      }
      setSettings(next)
      saveTerminalSettings(next)
    },
    [settings],
  )

  return { settings, setShellIntegration, setScrollback }
}
