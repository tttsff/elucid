import { invoke } from '@tauri-apps/api/core'

/** Ask the desktop runtime to shrink/restore the native window. */
export async function enterVoiceWindowMode(): Promise<void> {
  try {
    await invoke('voice_window_mode', { active: true })
  } catch (error) {
    // Browser previews do not have a native window to resize.
    console.debug('Elucid voice window is using compact CSS mode', error)
  }
}

export async function exitVoiceWindowMode(): Promise<void> {
  try {
    await invoke('voice_window_mode', { active: false })
  } catch (error) {
    console.debug('Elucid voice window could not restore its geometry', error)
  }
}

/** Room for the bar and for what is shown below it. */
export async function setVoiceWindowHeight(height: number): Promise<void> {
  try {
    await invoke('voice_window_height', { height: Math.ceil(height) })
  } catch (error) {
    console.debug('Elucid voice window kept its height', error)
  }
}
