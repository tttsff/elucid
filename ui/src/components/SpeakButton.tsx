import { LoaderCircle, Volume2, VolumeX } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { speakText } from '../api'
import { STOP_SPEECH_EVENT, speakableText, stopActiveSpeech } from '../voice'
import type { VoiceStatus } from '../types'
import { confirmAction } from '../confirm'

export type SpeakButtonProps = {
  text: string
  voiceStatus: VoiceStatus | null
  disabled?: boolean
  onOpenSettings: () => void
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The reply could not be read aloud.'
}

function base64Blob(data: string, mime: string): Blob {
  const binary = window.atob(data)
  const bytes = new Uint8Array(binary.length)
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index)
  }
  return new Blob([bytes], { type: mime || 'audio/wav' })
}

export function SpeakButton({
  text,
  voiceStatus,
  disabled = false,
  onOpenSettings,
}: SpeakButtonProps) {
  const [loading, setLoading] = useState(false)
  const [playing, setPlaying] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const audioRef = useRef<HTMLAudioElement | null>(null)
  const urlRef = useRef<string | null>(null)
  const mountedRef = useRef(true)
  const clipped = speakableText(text)

  const stop = useCallback(() => {
    audioRef.current?.pause()
    audioRef.current = null
    if (urlRef.current) {
      URL.revokeObjectURL(urlRef.current)
      urlRef.current = null
    }
    setPlaying(false)
  }, [])

  useEffect(() => {
    mountedRef.current = true
    window.addEventListener(STOP_SPEECH_EVENT, stop)
    return () => {
      mountedRef.current = false
      window.removeEventListener(STOP_SPEECH_EVENT, stop)
      stop()
    }
  }, [stop])

  if (!clipped) return null

  async function speak() {
    if (loading) return
    if (playing) {
      stop()
      return
    }
    if (!voiceStatus?.ttsConfigured) {
      onOpenSettings()
      return
    }
    setError(null)
    const remote = !voiceStatus.ttsLocal
    if (
      remote &&
      !(await confirmAction(
        'Send this reply text to the remote text-to-speech endpoint?',
      ))
    ) {
      return
    }
    stopActiveSpeech()
    setLoading(true)
    try {
      const audio = await speakText({
        text: clipped,
        consentRemote: remote,
      })
      if (!mountedRef.current) return
      const url = URL.createObjectURL(base64Blob(audio.dataBase64, audio.mime))
      urlRef.current = url
      const element = new Audio(url)
      audioRef.current = element
      element.onended = () => {
        if (!mountedRef.current) return
        setPlaying(false)
        if (urlRef.current) {
          URL.revokeObjectURL(urlRef.current)
          urlRef.current = null
        }
      }
      element.onerror = () => {
        if (!mountedRef.current) return
        setError('The audio could not be played.')
        setPlaying(false)
      }
      await element.play()
      if (mountedRef.current) setPlaying(true)
    } catch (reason: unknown) {
      if (mountedRef.current) setError(errorMessage(reason))
    } finally {
      if (mountedRef.current) setLoading(false)
    }
  }

  const label = loading
    ? 'Preparing audio…'
    : playing
      ? 'Stop reading the reply'
      : voiceStatus?.ttsConfigured
        ? 'Read the reply aloud'
        : 'Configure voice to read the reply aloud'
  return (
    <span className="agent-speak">
      <button
        type="button"
        className="agent-speak-button"
        aria-label={label}
        title={label}
        disabled={disabled || loading}
        onClick={() => void speak()}
      >
        {loading ? (
          <LoaderCircle className="spin" size={12} aria-hidden="true" />
        ) : playing ? (
          <VolumeX size={12} aria-hidden="true" />
        ) : (
          <Volume2 size={12} aria-hidden="true" />
        )}
        {playing ? 'Stop' : 'Read aloud'}
      </button>
      {error ? (
        <span className="agent-speak-error" role="alert">
          {error}
        </span>
      ) : null}
    </span>
  )
}
