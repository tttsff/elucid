type KeyEvent = { nativeEvent: { isComposing: boolean; keyCode: number } }

/**
 * True while an input method owns the key. WebKit reports the Enter that
 * confirms a composition with `isComposing` false but key code 229.
 */
export function isImeKey(event: KeyEvent): boolean {
  return event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
}
