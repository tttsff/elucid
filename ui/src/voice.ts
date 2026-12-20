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
    .replace(/`([^`]*)`/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/\*\*([^*]+)\*\*/g, '$1')
    .replace(/(^|\s)\*([^*]+)\*(?=\s|$)/g, '$1$2')
    .replace(/\s+/g, ' ')
    .trim()
}
