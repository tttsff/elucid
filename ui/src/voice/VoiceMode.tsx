import { useEffect, useState } from 'react'
import { Eye, EyeOff, Mic, Settings, Square, X } from 'lucide-react'
import {
  cancelAi,
  cancelVoiceRecording,
  captureScreen,
  explainWithAi,
  getAiProviders,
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
import { stopActiveSpeech } from '../voice'
import { classifyVoiceCommand, defaultProvider, providerLabel, wakeWordMatches } from './runtime'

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
  const [consentRemote, setConsentRemote] = useState(false)
  const [localSpeech, setLocalSpeech] = useState(true)
  const [speakEnabled, setSpeakEnabled] = useState(true)
  const [pendingApproval, setPendingApproval] = useState<string | null>(null)
  const [approvedText, setApprovedText] = useState<string | null>(null)
  const [history, setHistory] = useState<Array<{ role: 'user' | 'assistant'; content: string }>>([])

  const provider = providers.find((item) => item.id === providerId) ?? null
  const lookEnabled = Boolean(status?.settings?.includeScreen)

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
        if (!cancelled) setError(reason instanceof Error ? reason.message : String(reason))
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
      .catch((reason: unknown) => setError(reason instanceof Error ? reason.message : String(reason)))
  }, [providerId, providers])

  const runAssistant = async (text: string, approved = false) => {
    const clean = text.trim()
    if (!clean) return
    const risk = classifyVoiceCommand(clean)
    if (risk === 'blocked') {
      setError('This command is hard blocked by the safety gate.')
      return
    }
    if (risk === 'approval' && !approved && approvedText !== clean) {
      setPendingApproval(clean)
      return
    }
    if (!provider) {
      setError('Choose an AI provider first.')
      return
    }
    if (!provider.local && !consentRemote) {
      setError('Remote AI requires your consent.')
      return
    }
    if (!localSpeech && !consentRemote) {
      setError('Remote speech requires your consent.')
      return
    }
    setPendingApproval(null)
    setApprovedText(clean)
    setLastTranscript(clean)
    setError(null)
    setAnswer('')
    let images: string[] | undefined
    if (status?.settings?.includeScreen) {
      try {
        const shot = await captureScreen()
        images = [shot.dataUrl]
      } catch (reason: unknown) {
        setError(
          `Screen capture failed: ${reason instanceof Error ? reason.message : String(reason)}`,
        )
      }
    }
    const nextHistory = [...history, { role: 'user' as const, content: clean }]
    setHistory(nextHistory)
    try {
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
            if (speakEnabled) {
              void speakText({ text: event.answer, consentRemote }).catch((reason: unknown) => {
                setError(reason instanceof Error ? reason.message : String(reason))
              })
            }
          } else {
            setError(event.message)
          }
        },
      )
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  const record = async () => {
    if (recording) {
      try {
        const result = await stopVoiceRecording()
        setRecording(false)
        setTranscript(result.text)
        if (!wakeWordMatches(result.text, 'elucid') && !wakeWordMatches(result.text, 'hey elucid')) {
          setError('Say “Elucid” before your command.')
          return
        }
        await runAssistant(result.text)
      } catch (reason: unknown) {
        setRecording(false)
        setError(reason instanceof Error ? reason.message : String(reason))
      }
      return
    }
    try {
      await startVoiceRecording(consentRemote)
      setRecording(true)
      setError(null)
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  const stop = async () => {
    await cancelAi()
    stopActiveSpeech()
    await cancelVoiceRecording().catch(() => undefined)
    setRecording(false)
    setError(null)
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
      setError(reason instanceof Error ? reason.message : String(reason))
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
      setError(reason instanceof Error ? reason.message : String(reason))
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
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  if (compact) {
    const ready = Boolean(provider && status?.sttConfigured)
    return (
      <header className="topbar voice-topbar" aria-label="Voice mode">
        <div className="voice-topbar-identity">
          <span
            className={`voice-status-dot${recording ? ' is-recording' : ''}`}
            aria-hidden="true"
          />
          <div>
            <strong>Voice mode</strong>
            <span>
              {provider ? `${provider.name} · ${provider.model}` : 'Voice setup required'}
            </span>
          </div>
        </div>
        <div className="voice-topbar-state" role="status">
          {error ? (
            <span className="voice-topbar-error" role="alert" title={error}>
              {error}
            </span>
          ) : recording ? (
            'Listening… say “Elucid”'
          ) : ready ? (
            'Ready · microphone'
          ) : (
            'Configure provider and speech'
          )}
        </div>
        <div className="voice-topbar-actions">
          <button
            type="button"
            className="topbar-action"
            onClick={() => void record()}
            aria-label={recording ? 'Stop recording' : 'Start voice recording'}
            title={recording ? 'Stop recording and send command' : 'Start voice recording'}
          >
            {recording ? <Square size={14} aria-hidden="true" /> : <Mic size={16} aria-hidden="true" />}
          </button>
          <button
            type="button"
            className="topbar-action"
            onClick={() => void stop()}
            aria-label="Stop agent"
            title="Stop agent and speech"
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
        <Button type="button" onClick={() => void record()}>
          {recording ? 'Stop recording' : 'Start recording'}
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
      {status ? <p className="agent-hint">Speech: {status.sttLocal ? 'local' : 'remote'} · {status.recording ? 'recording' : 'idle'}</p> : null}
      <p className="agent-hint">Wake word: “Elucid” · Stop: “stop” or Esc twice · Undo is available after actions.</p>
    </section>
  )
}
