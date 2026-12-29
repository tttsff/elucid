import { useEffect, useRef, useState } from 'react'
import { Eye, EyeOff, Mic, MicOff, Settings, Square, X } from 'lucide-react'
import {
  cancelAi,
  cancelVoiceRecording,
  captureScreen,
  explainWithAi,
  getAiProviders,
  getVoiceRecordingLevel,
  getVoiceStatus,
  listAiModels,
  saveAiProvider,
  setVoiceSettings,
  startVoiceRecording,
  stopVoiceRecording,
  speakText,
} from '../api'
import { tauriNocaApi } from '../noca/api'
import type {
  AiProvider,
  AiStreamEvent,
  VoiceStatus,
} from '../types'
import { Button } from '../components/ui/button'
import { OmniVoiceModelCard } from '../components/OmniVoiceModelCard'
import {
  STOP_SPEECH_EVENT,
  playVoiceAudio,
  stopActiveSpeech,
  stopVoiceAudioPlayback,
} from '../voice'
import { classifyVoiceCommand, defaultProvider, providerLabel } from './runtime'

const VAD_POLL_MS = 100
const VAD_MIN_RMS = 0.012
const VAD_NOISE_MULTIPLIER = 3
const VAD_MIN_VOICED_POLLS = 2
const VAD_MIN_SPEECH_MS = 350
const VAD_SILENCE_MS = 1300
const VAD_MAX_RECORDING_MS = 55_000

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms))
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return String(error)
}

export function VoiceMode({
  onExit,
  compact = false,
  onSetup,
  onStart,
}: {
  onExit: () => void
  compact?: boolean
  onSetup?: () => void
  onStart?: () => void
}) {
  const [providers, setProviders] = useState<AiProvider[]>([])
  const [providerId, setProviderId] = useState<string | null>(null)
  const [models, setModels] = useState<string[]>([])
  const [model, setModel] = useState('')
  const [status, setStatus] = useState<VoiceStatus | null>(null)
  const [transcript, setTranscript] = useState('')
  const [lastTranscript, setLastTranscript] = useState('')
  const [answer, setAnswer] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [recording, setRecording] = useState(false)
  const [hearing, setHearing] = useState(false)
  const [listening, setListening] = useState(false)
  const [processing, setProcessing] = useState(false)
  const [speaking, setSpeaking] = useState(false)
  const [cycleTick, setCycleTick] = useState(0)
  const [consentRemote, setConsentRemote] = useState(false)
  const [localSpeech, setLocalSpeech] = useState(true)
  const [speakEnabled, setSpeakEnabled] = useState(true)
  const [pendingApproval, setPendingApproval] = useState<string | null>(null)
  const [approvedText, setApprovedText] = useState<string | null>(null)
  const [history, setHistory] = useState<Array<{ role: 'user' | 'assistant'; content: string }>>([])

  const consentRemoteRef = useRef(consentRemote)
  consentRemoteRef.current = consentRemote
  const runAssistantRef = useRef<(text: string, approved?: boolean) => Promise<boolean>>(
    async () => false,
  )
  const autoListenRef = useRef(false)

  const provider = providers.find((item) => item.id === providerId) ?? null
  const lookEnabled = Boolean(status?.settings?.includeScreen)
  const ready = Boolean(provider && status?.sttConfigured)

  useEffect(() => {
    let cancelled = false
    void Promise.all([getAiProviders(), getVoiceStatus()])
      .then(([nextProviders, nextStatus]) => {
        if (cancelled) return
        setProviders(nextProviders)
        setStatus(nextStatus)
        const initial = defaultProvider(nextProviders)
        setProviderId(initial?.id ?? null)
        setLocalSpeech(nextStatus.sttLocal)
      })
      .catch((reason: unknown) => {
        if (!cancelled) setError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => {
    if (!providerId) {
      setModels([])
      setModel('')
      return
    }
    const selected = providers.find((item) => item.id === providerId)
    setModel(selected?.model ?? '')
    void listAiModels(providerId)
      .then(setModels)
      .catch((reason: unknown) => setError(errorMessage(reason)))
  }, [providerId, providers])

  useEffect(() => {
    const onStop = () => {
      stopVoiceAudioPlayback()
    }
    window.addEventListener(STOP_SPEECH_EVENT, onStop)
    return () => window.removeEventListener(STOP_SPEECH_EVENT, onStop)
  }, [])

  // Voice mode is hands-free: start continuous listening as soon as it is ready.
  useEffect(() => {
    if (!compact || !ready || autoListenRef.current) return
    autoListenRef.current = true
    setListening(true)
  }, [compact, ready])

  const runAssistant = async (text: string, approved = false): Promise<boolean> => {
    const clean = text.trim()
    if (!clean) return false
    const risk = classifyVoiceCommand(clean)
    if (risk === 'blocked') {
      setError('This command is hard blocked by the safety gate.')
      return false
    }
    if (risk === 'approval' && !approved && approvedText !== clean) {
      setPendingApproval(clean)
      return false
    }
    if (!provider) {
      setError('Choose an AI provider first.')
      return false
    }
    if (!provider.local && !consentRemote) {
      setError('Remote AI requires your consent.')
      return false
    }
    if (!localSpeech && !consentRemote) {
      setError('Remote speech requires your consent.')
      return false
    }
    setPendingApproval(null)
    setApprovedText(clean)
    setLastTranscript(clean)
    setError(null)
    setAnswer('')
    setProcessing(true)
    try {
      let images: string[] | undefined
      if (status?.settings?.includeScreen) {
        try {
          const shot = await captureScreen()
          images = [shot.dataUrl]
        } catch (reason: unknown) {
          setError(`Screen capture failed: ${errorMessage(reason)}`)
        }
      }
      const nextHistory = [...history, { role: 'user' as const, content: clean }]
      setHistory(nextHistory)
      type Outcome = { answer?: string; error?: string; cancelled?: boolean }
      let settled = false
      let resolveOutcome: (value: Outcome) => void = () => undefined
      const outcomePromise = new Promise<Outcome>((resolve) => {
        resolveOutcome = resolve
      })
      const settle = (value: Outcome) => {
        if (settled) return
        settled = true
        resolveOutcome(value)
      }
      await explainWithAi(
        {
          target: { kind: 'search', query: clean },
          question: clean,
          profileId: provider.id,
          includeValues: false,
          consentRemote,
          history,
          images,
        },
        (event: AiStreamEvent) => {
          if (event.type === 'delta') {
            setAnswer((current) => current + event.text)
          } else if (event.type === 'done') {
            setAnswer(event.answer)
            setHistory((current) => [...current, { role: 'assistant', content: event.answer }])
            settle({ answer: event.answer })
          } else if (event.code === 'cancelled') {
            settle({ cancelled: true })
          } else {
            setError(event.message)
            settle({ error: event.message })
          }
        },
      )
      if (!settled) {
        // The invoke resolves just before the final channel event sometimes.
        await Promise.race([outcomePromise, delay(1200)])
      }
      if (!settled) settle({ error: 'The AI stream ended without an answer.' })
      const outcome = await outcomePromise
      if (outcome.answer && speakEnabled) {
        setSpeaking(true)
        try {
          const audio = await speakText({ text: outcome.answer, consentRemote })
          await playVoiceAudio(audio)
        } catch (reason: unknown) {
          setError(errorMessage(reason))
        } finally {
          setSpeaking(false)
        }
      }
      return Boolean(outcome.answer)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
      return false
    } finally {
      setProcessing(false)
    }
  }
  runAssistantRef.current = runAssistant

  // Continuous hands-free loop: listen, detect the end of an utterance (VAD),
  // transcribe, answer and speak, then start listening again.
  useEffect(() => {
    if (!ready || !listening || processing || speaking || pendingApproval) return
    let cancelled = false
    const run = async () => {
      try {
        await startVoiceRecording(consentRemoteRef.current)
      } catch (reason: unknown) {
        if (cancelled) return
        setError(errorMessage(reason))
        setListening(false)
        return
      }
      if (cancelled) {
        void cancelVoiceRecording().catch(() => undefined)
        return
      }
      setRecording(true)
      setHearing(false)
      let noiseFloor = 0.01
      let voicedPolls = 0
      let voicedSince = 0
      let speechStarted = false
      let speechStartAt = 0
      let lastSpeechAt = 0
      let utterance = false
      const speechLongEnough = () =>
        speechStarted && lastSpeechAt - speechStartAt >= VAD_MIN_SPEECH_MS
      try {
        while (!cancelled) {
          await delay(VAD_POLL_MS)
          if (cancelled) break
          let level
          try {
            level = await getVoiceRecordingLevel()
          } catch {
            level = null
          }
          if (cancelled) break
          if (!level || !level.recording) {
            utterance = speechLongEnough()
            break
          }
          const threshold = Math.max(VAD_MIN_RMS, noiseFloor * VAD_NOISE_MULTIPLIER)
          if (level.rms > threshold) {
            if (voicedPolls === 0) voicedSince = level.elapsedMs
            voicedPolls += 1
            if (!speechStarted && voicedPolls >= VAD_MIN_VOICED_POLLS) {
              speechStarted = true
              speechStartAt = voicedSince
              setHearing(true)
              setError(null)
            }
            if (speechStarted) lastSpeechAt = level.elapsedMs
          } else {
            voicedPolls = 0
            if (!speechStarted) noiseFloor = noiseFloor * 0.97 + level.rms * 0.03
          }
          if (speechStarted && level.elapsedMs - lastSpeechAt >= VAD_SILENCE_MS) {
            utterance = speechLongEnough()
            break
          }
          if (level.elapsedMs >= VAD_MAX_RECORDING_MS) {
            utterance = speechLongEnough()
            break
          }
        }
      } catch (reason: unknown) {
        if (!cancelled) setError(errorMessage(reason))
      }
      setRecording(false)
      setHearing(false)
      if (cancelled) {
        void cancelVoiceRecording().catch(() => undefined)
        return
      }
      if (!utterance) {
        void cancelVoiceRecording().catch(() => undefined)
        setCycleTick((value) => value + 1)
        return
      }
      try {
        const result = await stopVoiceRecording()
        if (cancelled) return
        const text = result.text.trim()
        setTranscript(text)
        if (text) {
          await runAssistantRef.current(text)
          return
        }
      } catch (reason: unknown) {
        if (!cancelled) setError(errorMessage(reason))
      }
      if (!cancelled) setCycleTick((value) => value + 1)
    }
    void run()
    return () => {
      cancelled = true
      setRecording(false)
      setHearing(false)
      void cancelVoiceRecording().catch(() => undefined)
    }
  }, [ready, listening, processing, speaking, pendingApproval, cycleTick])

  const toggleListening = () => {
    setError(null)
    setListening((current) => !current)
  }

  const stop = async () => {
    await cancelAi().catch(() => undefined)
    stopActiveSpeech()
    stopVoiceAudioPlayback()
    await cancelVoiceRecording().catch(() => undefined)
    setRecording(false)
    setHearing(false)
    setProcessing(false)
    setSpeaking(false)
    setError(null)
    setCycleTick((value) => value + 1)
  }

  const changeModel = async (nextModel: string) => {
    setModel(nextModel)
    if (!provider) return
    try {
      const updated = await saveAiProvider({
        id: provider.id,
        name: provider.name,
        kind: provider.kind,
        baseUrl: provider.baseUrl,
        model: nextModel,
        timeoutMs: provider.timeoutMs,
        contextTokens: provider.contextTokens,
        isDefault: provider.isDefault,
      })
      setProviders((current) => current.map((item) => item.id === updated.id ? updated : item))
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    }
  }

  const refreshProviders = async (preferredEndpoint?: string) => {
    try {
      const nextProviders = await getAiProviders()
      setProviders(nextProviders)
      const preferred = preferredEndpoint
        ? nextProviders.find(
            (item) =>
              item.baseUrl === preferredEndpoint || item.name === 'Local MiniCPM-o 5.5',
          )
        : null
      if (preferred) setProviderId(preferred.id)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    }
  }

  const updateIncludeScreen = async (next: boolean) => {
    if (!status) return
    try {
      const updated = await setVoiceSettings({
        ...status.settings,
        includeScreen: next,
      })
      setStatus(updated)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    }
  }

  const speechStateLabel = processing
    ? 'thinking'
    : speaking
      ? 'speaking'
      : recording
        ? hearing
          ? 'hearing you'
          : 'listening'
        : listening
          ? 'waiting for speech'
          : 'paused'

  if (compact) {
    const statusLabel = error
      ? null
      : processing
        ? 'Thinking…'
        : speaking
          ? 'Speaking…'
          : recording
            ? hearing
              ? 'Hearing you…'
              : 'Listening…'
            : listening
              ? 'Listening…'
              : ready
                ? 'Paused · press the mic to listen'
                : 'Configure provider and speech'
    return (
      <header className="topbar voice-topbar" aria-label="Voice mode">
        <div className="voice-topbar-identity">
          <span
            className={`voice-status-dot${recording || processing || speaking ? ' is-recording' : ''}`}
            aria-hidden="true"
          />
          <div>
            <strong>Voice mode</strong>
            <span>
              {provider ? `${provider.name} · ${provider.model}` : 'Voice setup required'}
            </span>
          </div>
        </div>
        <div className="voice-topbar-state" role="status" title={answer || lastTranscript || undefined}>
          {error ? (
            <span className="voice-topbar-error" role="alert" title={error}>
              {error}
            </span>
          ) : (
            statusLabel
          )}
        </div>
        <div className="voice-topbar-actions">
          <button
            type="button"
            className={`topbar-action${listening ? ' is-active' : ''}`}
            onClick={toggleListening}
            aria-label={listening ? 'Pause listening' : 'Start listening'}
            aria-pressed={listening}
            title={listening ? 'Pause hands-free listening' : 'Start hands-free listening'}
          >
            {listening ? <Mic size={16} aria-hidden="true" /> : <MicOff size={16} aria-hidden="true" />}
          </button>
          <button
            type="button"
            className="topbar-action"
            onClick={() => void stop()}
            aria-label="Stop agent"
            title="Stop the current answer and speech"
          >
            <Square size={14} aria-hidden="true" />
          </button>
          <button
            type="button"
            className={`topbar-action${lookEnabled ? ' is-active' : ''}`}
            onClick={() => void updateIncludeScreen(!lookEnabled)}
            aria-label={lookEnabled ? 'Stop looking at the screen' : 'Look at the screen'}
            aria-pressed={lookEnabled}
            title={
              lookEnabled
                ? 'Screen vision is on for each command'
                : 'Include a screen capture with each command'
            }
          >
            {lookEnabled ? (
              <Eye size={16} aria-hidden="true" />
            ) : (
              <EyeOff size={16} aria-hidden="true" />
            )}
          </button>
          {onSetup ? (
            <button
              type="button"
              className="topbar-action"
              onClick={onSetup}
              aria-label="Voice settings"
              title="Voice settings"
            >
              <Settings size={16} aria-hidden="true" />
            </button>
          ) : null}
          <button
            type="button"
            className="topbar-action"
            onClick={onExit}
            aria-label="Exit voice mode"
            title="Exit voice mode"
          >
            <X size={16} aria-hidden="true" />
          </button>
        </div>
        {pendingApproval ? (
          <div className="voice-topbar-approval" role="alertdialog" aria-label="Approval required">
            <span>Approve action?</span>
            <button type="button" onClick={() => void runAssistant(pendingApproval, true)}>Approve</button>
            <button type="button" onClick={() => setPendingApproval(null)}>Deny</button>
          </div>
        ) : null}
      </header>
    )
  }

  return (
    <section className="voice-mode" aria-label="Voice assistant">
      <header className="voice-mode-header">
        <div>
          <h1>Voice setup</h1>
          <p className="voice-setup-hint">Configure provider and local speech before starting the compact voice mode.</p>
        </div>
        <div className="voice-mode-header-actions">
          {onStart ? (
            <Button type="button" onClick={onStart} disabled={!provider}>Start voice mode</Button>
          ) : null}
          <Button type="button" variant="outline" onClick={onExit}>Project mode</Button>
        </div>
      </header>
      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Provider & speech</p>
          <h2 className="section-title">Choose how Elucid listens and thinks</h2>
        </div>
        <div className="voice-mode-grid">
        <label>
          AI provider
          <select className="control-input" value={providerId ?? ''} onChange={(event) => setProviderId(event.target.value || null)}>
            <option value="">Choose provider</option>
            {providers.map((item) => (
              <option key={item.id} value={item.id}>{providerLabel(item)}</option>
            ))}
          </select>
        </label>
        <label>
          Model
          <select className="control-input" value={model} onChange={(event) => void changeModel(event.target.value)} disabled={!provider}>
            {models.length > 0 ? models.map((item) => <option key={item} value={item}>{item}</option>) : <option value={model}>{model || 'Default'}</option>}
          </select>
        </label>
        <label>
          <input type="checkbox" checked={localSpeech} onChange={(event) => setLocalSpeech(event.target.checked)} />
          Local speech (STT/TTS)
        </label>
        <label>
          <input type="checkbox" checked={consentRemote} onChange={(event) => setConsentRemote(event.target.checked)} />
          Allow remote speech and AI APIs
        </label>
        <label>
          <input type="checkbox" checked={speakEnabled} onChange={(event) => setSpeakEnabled(event.target.checked)} />
          Speak answers
        </label>
        <label>
          <input
            type="checkbox"
            checked={lookEnabled}
            onChange={(event) => void updateIncludeScreen(event.target.checked)}
          />
          Look at the screen (vision models)
        </label>
        </div>
      </div>
      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Voice model</p>
          <h2 className="section-title">Local omni model — see, listen and speak</h2>
        </div>
        <OmniVoiceModelCard
          onApplied={(updated) => {
            setStatus(updated)
            setLocalSpeech(updated.sttLocal)
            setError(null)
            void refreshProviders(updated.settings.sttBaseUrl)
          }}
        />
      </div>
      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Command</p>
          <h2 className="section-title">What should Elucid do?</h2>
        </div>
        <div className="voice-mode-controls">
        <Button type="button" onClick={toggleListening} disabled={!ready && !listening}>
          {listening ? 'Stop listening' : 'Start listening'}
        </Button>
        <Button type="button" variant="outline" onClick={() => void stop()}>Stop</Button>
        <Button type="button" variant="outline" onClick={() => void tauriNocaApi.undo?.()}>Undo last</Button>
        <Button type="button" variant="outline" disabled={!lastTranscript} onClick={() => void runAssistant(lastTranscript)}>Repeat last</Button>
      </div>
      <label>
        Transcript or type a command
        <textarea
          className="control-input"
          value={transcript}
          onChange={(event) => setTranscript(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && !event.shiftKey) {
              event.preventDefault()
              void runAssistant(transcript)
            }
          }}
        />
      </label>
        <Button type="button" className="voice-send-button" onClick={() => void runAssistant(transcript)}>Send</Button>
      </div>
      {pendingApproval ? (
        <div className="voice-approval" role="alertdialog" aria-label="Approval required">
          <p>Approve this action: <strong>{pendingApproval}</strong></p>
          <Button type="button" onClick={() => void runAssistant(pendingApproval, true)}>Approve</Button>
          <Button type="button" variant="outline" onClick={() => setPendingApproval(null)}>Deny</Button>
        </div>
      ) : null}
      {error ? <p role="alert">{error}</p> : null}
      {answer ? <div className="voice-answer" aria-live="polite"><h2>Answer</h2><p>{answer}</p></div> : null}
      {status ? <p className="agent-hint">Speech: {status.sttLocal ? 'local' : 'remote'} · {speechStateLabel}</p> : null}
      <p className="agent-hint">Speak naturally while voice mode is active — Elucid listens continuously and pauses while it thinks or speaks. Stop: button or Esc twice · Undo is available after actions.</p>
    </section>
  )
}
