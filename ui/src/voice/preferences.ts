/** What voice mode remembers between its setup page and the bar. */
export type VoicePreferences = {
  /** Words, and pictures of the screen, may go to a remote service. */
  consentRemote: boolean
  speak: boolean
}

const SPEAK_KEY = 'elucid.voice.speak.v1'
const CONSENT_KEY = 'elucid.voice.consent.v1'

export function readVoicePreferences(): VoicePreferences {
  try {
    return {
      // Consent lasts until Elucid is closed; it is not a setting for good.
      consentRemote: sessionStorage.getItem(CONSENT_KEY) === '1',
      speak: localStorage.getItem(SPEAK_KEY) !== '0',
    }
  } catch {
    return { consentRemote: false, speak: true }
  }
}

export function writeVoicePreferences(preferences: VoicePreferences): void {
  try {
    sessionStorage.setItem(CONSENT_KEY, preferences.consentRemote ? '1' : '0')
    localStorage.setItem(SPEAK_KEY, preferences.speak ? '1' : '0')
  } catch {
    // Storage may be off: the choice then lasts as long as the page.
  }
}
