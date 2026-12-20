import { useCallback, useRef } from 'react'

/**
 * Focus history lets modal dialogs restore focus to the most recent still-connected
 * control, including when the previous control lived in a dialog that has since closed.
 * Base UI restores focus to a Dialog.Trigger by default; Engine opens most dialogs from
 * shortcuts and command-palette actions, so those dialogs need an explicit final focus.
 */
const history: HTMLElement[] = []
let listening = false

function rememberFocus(event: FocusEvent) {
  const target = event.target
  if (!(target instanceof HTMLElement)) return
  if (target === document.body || target === document.documentElement) return
  if (history[history.length - 1] === target) return
  history.push(target)
  if (history.length > 100) history.shift()
}

export function installFocusHistory() {
  if (listening || typeof document === 'undefined') return
  listening = true
  document.addEventListener('focusin', rememberFocus, true)
}

if (typeof document !== 'undefined') installFocusHistory()

export function useDialogFocusReturn() {
  const popupRef = useRef<HTMLDivElement | null>(null)
  const finalFocus = useCallback((): HTMLElement | boolean => {
    const popup = popupRef.current
    const active = document.activeElement
    const focusIsInsidePopup = active instanceof HTMLElement && popup?.contains(active) === true
    const focusIsUsable =
      active instanceof HTMLElement &&
      active !== document.body &&
      active !== document.documentElement &&
      active.isConnected
    // A command in a closing palette may already have opened and focused another
    // dialog. Never pull focus back out of that destination.
    if (!focusIsInsidePopup && focusIsUsable) return false
    for (let index = history.length - 1; index >= 0; index -= 1) {
      const candidate = history[index]
      if (!candidate?.isConnected) continue
      if (popup?.contains(candidate)) continue
      return candidate
    }
    // Let Base UI use its own trigger/default restoration when no history is usable.
    return true
  }, [])
  return { popupRef, finalFocus }
}
