import { ask } from '@tauri-apps/plugin-dialog'

export type ConfirmOptions = {
  title?: string
  okLabel?: string
  cancelLabel?: string
}

/**
 * Ask the user to confirm a guarded or destructive action.
 *
 * Uses the native Tauri message dialog inside the desktop shell (WebKitGTK and
 * WKWebView both block or ignore `window.confirm` outside a browser tab) and
 * falls back to `window.confirm` when the Tauri bridge is unavailable.
 */
export async function confirmAction(
  message: string,
  options: ConfirmOptions = {},
): Promise<boolean> {
  try {
    return await ask(message, {
      title: options.title ?? 'Elucid',
      kind: 'warning',
      okLabel: options.okLabel ?? 'Confirm',
      cancelLabel: options.cancelLabel ?? 'Cancel',
    })
  } catch {
    return window.confirm(message)
  }
}
