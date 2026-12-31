export const STOP_SPEECH_EVENT = 'engine-stop-speech'

/** Stop whichever reply is currently being read aloud. */
export function stopActiveSpeech() {
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new Event(STOP_SPEECH_EVENT))
  }
}

/** Read only prose. Fenced code and link targets are not spoken. */
export function speakableText(raw: string): string {
  return raw
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/```[\s\S]*$/g, ' ')
    .replace(/`([^`]*)`/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/\*\*([^*]+)\*\*/g, '$1')
    .replace(/(^|\s)\*([^*]+)\*(?=\s|$)/g, '$1$2')
    .replace(/\s+/g, ' ')
    .trim()
}

let activeVoiceAudio: HTMLAudioElement | null = null
let activeVoiceAudioUrl: string | null = null
let activeVoiceAudioStop: (() => void) | null = null

/** Stop any reply audio currently played by voice mode. Resolves its pending promise. */
export function stopVoiceAudioPlayback() {
  if (activeVoiceAudio) {
    try {
      activeVoiceAudio.pause()
    } catch {
      // ignore playback teardown errors
    }
    activeVoiceAudio = null
  }
  if (activeVoiceAudioUrl) {
    URL.revokeObjectURL(activeVoiceAudioUrl)
    activeVoiceAudioUrl = null
  }
  const stop = activeVoiceAudioStop
  activeVoiceAudioStop = null
  stop?.()
}

/** Play a base64 voice reply and resolve when playback ends or is stopped. */
export async function playVoiceAudio(audio: { dataBase64: string; mime: string }): Promise<void> {
  stopVoiceAudioPlayback()
  const binary = window.atob(audio.dataBase64)
  const bytes = new Uint8Array(binary.length)
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index)
  }
  const url = URL.createObjectURL(new Blob([bytes], { type: audio.mime || 'audio/wav' }))
  activeVoiceAudioUrl = url
  const element = new Audio(url)
  activeVoiceAudio = element
  await new Promise<void>((resolve) => {
    let finished = false
    const finish = () => {
      if (finished) return
      finished = true
      if (activeVoiceAudio === element) {
        activeVoiceAudio = null
        activeVoiceAudioStop = null
        if (activeVoiceAudioUrl === url) {
          URL.revokeObjectURL(url)
          activeVoiceAudioUrl = null
        }
      }
      resolve()
    }
    activeVoiceAudioStop = finish
    element.onended = finish
    element.onerror = finish
    try {
      const playback = element.play()
      if (playback && typeof playback.catch === 'function') {
        playback.catch(() => finish())
      }
    } catch {
      finish()
    }
  })
}
