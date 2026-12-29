import { useEffect, useRef, useState } from 'react'
import { Eye, EyeOff, Mic, MicOff, Settings, Square, X } from 'lucide-react'
import {
  approveAgentTool,
  cancelAgent,
  cancelAi,
  cancelVoiceRecording,
  captureScreen,
  createAgentSession,
  explainWithAi,
  getAiProviders,
  getOmniRuntimeStatus,
  getVoiceRecordingLevel,
  getVoiceStatus,
  listAiModels,
  saveAiProvider,
  startOmniRuntime,
  sendAgentMessage,
  setVoiceSettings,
  startVoiceRecording,
  stopVoiceRecording,
  speakText,
} from '../api'
import { tauriNocaApi } from '../noca/api'
import type {
  AgentStreamEvent,
  AiProvider,
  AiStreamEvent,
  VoiceStatus,
} from '../types'
import { Button } from '../components/ui/button'
import { OmniVoiceModelCard } from '../components/OmniVoiceModelCard'
import { TinyAsrModelCard } from '../components/TinyAsrModelCard'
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

type AgentApproval = { callId: string; tool: string; summary: string }

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms))
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return String(error)
}

function approvalDecisionFromSpeech(text: string): 'approve' | 'deny' | null {
  const words = text
    .toLowerCase()
    .replace(/[^a-zåäö\s]/gi, ' ')
    .trim()
    .split(/\s+/)
    .filter(Boolean)
  if (words.length === 0 || words.length > 5) return null
  const joined = words.join(' ')
  const deny = ['no', 'nope', 'deny', 'cancel', 'stop', 'nej', 'avbryt', 'inte', 'neka']
  const approve = [
    'yes', 'yeah', 'yep', 'approve', 'ok', 'okay', 'sure', 'go', 'ja', 'jo',
    'godkänn', 'godkann', 'kör', 'kor', 'tillåt', 'tillat',
  ]
  if (deny.some((word) => words.includes(word)) || joined === 'no thanks' || joined === 'do not') {
    return 'deny'
  }
  if (approve.some((word) => words.includes(word)) || joined === 'do it' || joined === 'go ahead') {
    return 'approve'
  }
  return null
}

export function VoiceMode({
  onExit,
  compact = false,
  onSetup,
  onStart,
  onOpenModels,
}: {
  onExit: () => void
  compact?: boolean
  onSetup?: () => void
  onStart?: () => void
  onOpenModels?: () => void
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
  const [agentApproval, setAgentApproval] = useState<AgentApproval | null>(null)
  const [history, setHistory] = useState<Array<{ role: 'user' | 'assistant'; content: string }>>([])
  const [enginePending, setEnginePending] = useState(false)

  const consentRemoteRef = useRef(consentRemote)
  consentRemoteRef.current = consentRemote
  const runAssistantRef = useRef<(text: string) => Promise<boolean>>(async () => false)
  const decideApprovalRef = useRef<(decision: 'approve' | 'deny') => Promise<void>>(async () => undefined)
  const agentApprovalRef = useRef<AgentApproval | null>(null)
  const agentSessionRef = useRef<string | null>(null)
  const autoListenRef = useRef(false)
  const autoStartRef = useRef(false)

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

  // Entering compact voice mode should be one click: when the selected provider
  // is the local MiniCPM-o voice engine and it is not running yet, start it and
  // wait until it is ready before listening.
  useEffect(() => {
    if (!compact || !provider || autoStartRef.current) return
    const localOmni = provider.name === 'Local MiniCPM-o 5.5' || provider.model === 'minicpm-o-5.5'
    if (!localOmni) return
    autoStartRef.current = true
    let cancelled = false
    void (async () => {
      try {
        let runtime = await getOmniRuntimeStatus()
        if (cancelled || runtime.ready) return
        if (runtime.model.state !== 'ready') return
        setEnginePending(true)
        if (runtime.state !== 'starting') runtime = await startOmniRuntime()
        let attempts = 0
        while (!cancelled && !runtime.ready && runtime.state !== 'failed' && attempts < 240) {
          await new Promise((resolve) => window.setTimeout(resolve, 1500))
          runtime = await getOmniRuntimeStatus()
          attempts += 1
        }
        if (cancelled) return
        if (!runtime.ready) {
          setError(runtime.error || 'The local voice engine did not start.')
        } else {
          const nextStatus = await getVoiceStatus()
          if (!cancelled) setStatus(nextStatus)
        }
      } catch (reason: unknown) {
        if (!cancelled) setError(errorMessage(reason))
      } finally {
        if (!cancelled) setEnginePending(false)
      }
    })()
    return () => {
      cancelled = true
    }
  }, [compact, provider])

  useEffect(() => {
    if (!compact || !ready || enginePending || autoListenRef.current) return
    autoListenRef.current = true
    setListening(true)
  }, [compact, ready, enginePending])

  const speakAnswer = async (text: string) => {
    if (!speakEnabled || !text.trim()) return
    setSpeaking(true)
    try {
      const audio = await speakText({ text, consentRemote })
      await playVoiceAudio(audio)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setSpeaking(false)
    }
  }

  const ensureAgentSession = async (): Promise<string> => {
    if (agentSessionRef.current) return agentSessionRef.current
    const session = await createAgentSession('build')
    agentSessionRef.current = session.id
    return session.id
  }

  // Read-only question/answer path, used when no project is open so an agent
  // session cannot be created (the assistant then answers without acting).
  const runExplainFallback = async (clean: string, images?: string[]): Promise<string | null> => {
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
    const nextHistory = [...history, { role: 'user' as const, content: clean }]
    setHistory(nextHistory)
    await explainWithAi(
      {
        target: { kind: 'search', query: clean },
        question: clean,
        profileId: provider?.id ?? null,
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
      await Promise.race([outcomePromise, delay(1200)])
    }
    if (!settled) settle({ error: 'The AI stream ended without an answer.' })
    const outcome = await outcomePromise
    if (outcome.error) setError((current) => current ?? outcome.error ?? null)
    return outcome.answer ?? null
  }

  const runAssistant = async (text: string): Promise<boolean> => {
    const clean = text.trim()
    if (!clean) return false
    const risk = classifyVoiceCommand(clean)
    if (risk === 'blocked') {
      setError('This command is hard blocked by the safety gate.')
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
      let sessionId: string | null = null
      try {
        sessionId = await ensureAgentSession()
      } catch {
        sessionId = null
      }
      if (!sessionId) {
        setError('Open a project to let Elucid act on your computer.')
        const answerText = await runExplainFallback(clean, images)
        if (!answerText) return false
        await speakAnswer(answerText)
        return true
      }
      type Outcome = { final?: string; error?: string; cancelled?: boolean }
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
      let finalAnswer = ''
      try {
        await sendAgentMessage(
          {
            sessionId,
            prompt: clean,
            profileId: provider.id,
            consentRemote,
            skillActivations: [],
            contextItems: [],
            images,
          },
          (event: AgentStreamEvent) => {
            if (event.type === 'delta') {
              setAnswer((current) => current + event.text)
            } else if (event.type === 'message') {
              const message = event.message
              if (message.role === 'assistant') {
                const metadata = message.metadata
                const hasToolCall =
                  metadata !== null &&
                  typeof metadata === 'object' &&
                  'toolCall' in (metadata as Record<string, unknown>)
                if (!hasToolCall && message.content.trim()) {
                  finalAnswer = message.content
                  setAnswer(message.content)
                }
              }
            } else if (event.type === 'approval_requested') {
              const approval = {
                callId: event.callId,
                tool: event.tool,
                summary: event.summary,
              }
              agentApprovalRef.current = approval
              setAgentApproval(approval)
            } else if (event.type === 'done') {
              settle({ final: finalAnswer })
            } else if (event.type === 'cancelled') {
              settle({ cancelled: true })
            } else if (event.type === 'error') {
              if (event.code !== 'cancelled') setError(event.message)
              settle({ error: event.message })
            }
          },
        )
        if (!settled) {
          await Promise.race([outcomePromise, delay(1500)])
        }
        if (!settled) settle({ final: finalAnswer })
        const outcome = await outcomePromise
        if (outcome.error) setError((current) => current ?? outcome.error ?? null)
        if (outcome.final) await speakAnswer(outcome.final)
        return Boolean(outcome.final)
      } catch (reason: unknown) {
        const message = errorMessage(reason)
        if (message.includes('belongs to another project')) {
          agentSessionRef.current = null
        }
        setError(message)
        return false
      } finally {
        agentApprovalRef.current = null
        setAgentApproval(null)
      }
    } catch (reason: unknown) {
      setError(errorMessage(reason))
      return false
    } finally {
      setProcessing(false)
    }
  }
  runAssistantRef.current = runAssistant

  const decideAgentApproval = async (decision: 'approve' | 'deny') => {
    const pending = agentApprovalRef.current
    if (!pending) return
    try {
      await approveAgentTool(pending.callId, decision)
      agentApprovalRef.current = null
      setAgentApproval(null)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    }
  }
  decideApprovalRef.current = decideAgentApproval

  // Continuous hands-free loop: listen, detect the end of an utterance (VAD),
  // transcribe, run the assistant, speak the reply, then listen again. While a
  // tool approval is pending the loop keeps listening for a spoken yes/no.
  useEffect(() => {
    if (!ready || !listening || speaking) return
    if (processing && !agentApproval) return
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
      // While a tool approval is pending, short yes/no answers must pass.
      const minSpeechMs = () => (agentApprovalRef.current ? 120 : VAD_MIN_SPEECH_MS)
      const silenceMs = () => (agentApprovalRef.current ? 700 : VAD_SILENCE_MS)
      const speechLongEnough = () =>
        speechStarted && lastSpeechAt - speechStartAt >= minSpeechMs()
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
          if (speechStarted && level.elapsedMs - lastSpeechAt >= silenceMs()) {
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
        if (agentApprovalRef.current) {
          const decision = approvalDecisionFromSpeech(text)
          if (decision) {
            await decideApprovalRef.current(decision)
            return
          }
          if (!cancelled) setCycleTick((value) => value + 1)
          return
        }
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
  }, [ready, listening, processing, speaking, agentApproval, cycleTick])

  const toggleListening = () => {
    setError(null)
    setListening((current) => !current)
  }

  const stop = async () => {
    await cancelAgent().catch(() => undefined)
    await cancelAi().catch(() => undefined)
    stopActiveSpeech()
    stopVoiceAudioPlayback()
    await cancelVoiceRecording().catch(() => undefined)
    agentApprovalRef.current = null
    setAgentApproval(null)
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
      : enginePending
        ? 'Starting local voice…'
        : speaking
          ? 'Speaking…'
          : agentApproval
            ? 'Approval needed…'
            : processing
              ? 'Thinking…'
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
        {agentApproval ? (
          <div className="voice-topbar-approval" role="alertdialog" aria-label="Approval required">
            <span title={agentApproval.summary}>Approve: {agentApproval.summary}?</span>
            <button type="button" onClick={() => void decideAgentApproval('approve')}>Approve</button>
            <button type="button" onClick={() => void decideAgentApproval('deny')}>Deny</button>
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
          {onOpenModels ? (
            <Button type="button" variant="outline" onClick={onOpenModels}>
              Models &amp; AI
            </Button>
          ) : null}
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
          {onOpenModels ? (
            <button
              type="button"
              className="ai-inline-button"
              onClick={onOpenModels}
            >
              Connect a paid API or local model…
            </button>
          ) : null}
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
          <p className="section-kicker">Speech input</p>
          <h2 className="section-title">TinyASR — tiny, fast local speech-to-text</h2>
        </div>
        <TinyAsrModelCard
          onApplied={(updated) => {
            setStatus(updated)
            setLocalSpeech(updated.sttLocal)
            setError(null)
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
      {agentApproval ? (
        <div className="voice-approval" role="alertdialog" aria-label="Approval required">
          <p>Approve this action: <strong>{agentApproval.summary}</strong></p>
          <Button type="button" onClick={() => void decideAgentApproval('approve')}>Approve</Button>
          <Button type="button" variant="outline" onClick={() => void decideAgentApproval('deny')}>Deny</Button>
        </div>
      ) : null}
      {error ? <p role="alert">{error}</p> : null}
      {answer ? <div className="voice-answer" aria-live="polite"><h2>Answer</h2><p>{answer}</p></div> : null}
      {status ? <p className="agent-hint">Speech: {status.sttLocal ? 'local' : 'remote'} · {speechStateLabel}</p> : null}
      <p className="agent-hint">Speech input: TinyASR (local) when enabled, otherwise your configured STT endpoint. Speak naturally while voice mode is active — Elucid listens continuously, acts on this computer with your approval, and pauses while it thinks or speaks. Stop: button or Esc twice · Undo is available after actions.</p>
    </section>
  )
}
