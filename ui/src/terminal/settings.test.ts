import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import {
  DEFAULT_TERMINAL_SETTINGS,
  TERMINAL_SETTINGS_STORAGE_KEY,
  loadTerminalSettings,
  saveTerminalSettings,
  useTerminalSettings,
} from './settings'

beforeEach(() => {
  window.localStorage.clear()
})

describe('loadTerminalSettings', () => {
  it('returns the default settings when storage is missing or corrupt', () => {
    expect(DEFAULT_TERMINAL_SETTINGS).toEqual({ shellIntegration: true })
    expect(loadTerminalSettings()).toEqual({ shellIntegration: true })
    const corrupt = [
      '',
      'not json',
      'null',
      '[]',
      '"text"',
      '{"shellIntegration":"yes"}',
      '{}',
    ]
    for (const raw of corrupt) {
      window.localStorage.setItem(TERMINAL_SETTINGS_STORAGE_KEY, raw)
      expect(loadTerminalSettings()).toEqual({ shellIntegration: true })
    }
  })

  it('uses the versioned storage key', () => {
    expect(TERMINAL_SETTINGS_STORAGE_KEY).toBe('engine.terminal.settings.v1')
  })
})

describe('saveTerminalSettings', () => {
  it('round-trips a disabled value through the versioned key', () => {
    saveTerminalSettings({ shellIntegration: false })
    expect(window.localStorage.getItem(TERMINAL_SETTINGS_STORAGE_KEY)).toBe(
      '{"shellIntegration":false}',
    )
    expect(loadTerminalSettings()).toEqual({ shellIntegration: false })
  })
})

describe('useTerminalSettings', () => {
  it('setShellIntegration persists the value and updates the hook state', () => {
    const { result } = renderHook(() => useTerminalSettings())
    expect(result.current.settings).toEqual({ shellIntegration: true })
    act(() => {
      result.current.setShellIntegration(false)
    })
    expect(result.current.settings).toEqual({ shellIntegration: false })
    expect(loadTerminalSettings()).toEqual({ shellIntegration: false })
    act(() => {
      result.current.setShellIntegration(true)
    })
    expect(result.current.settings).toEqual({ shellIntegration: true })
    expect(loadTerminalSettings()).toEqual({ shellIntegration: true })
  })

  it('starts from the stored value on mount', () => {
    saveTerminalSettings({ shellIntegration: false })
    const { result } = renderHook(() => useTerminalSettings())
    expect(result.current.settings).toEqual({ shellIntegration: false })
  })
})
