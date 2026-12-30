import { useEffect, useState } from 'react'
import { listAiModels, saveAiProvider } from '../api'
import { FastVoiceCard } from '../components/FastVoiceCard'
import { OmniVoiceModelCard } from '../components/OmniVoiceModelCard'
import { TinyAsrModelCard } from '../components/TinyAsrModelCard'
import { Button } from '../components/ui/button'
import type { VoiceStatus } from '../types'
import { errorMessage } from './conversation'
import type { ConversationStatus } from './conversation'
import { providerLabel } from './runtime'
import { useVoice } from './useVoice'

const EXAMPLES = [
  'Open YouTube and find a video about sourdough',
  'Set the volume to 40',
  'What is on my screen?',
  'Vad är klockan?',
]

const STATE: Record<ConversationStatus, string> = {
  off: 'not listening',
  starting: 'opening the microphone',
  listening: 'listening',
  hearing: 'hearing you',
  thinking: 'thinking',
  approval: 'waiting for a yes or no',
  speaking: 'speaking',
  paused: 'paused',
}

export function VoiceSetup({
  onExit,
  onStart,
  onOpenModels,
}: {
  onExit: () => void
  onStart?: () => void
  onOpenModels?: () => void
}) {
  const voice = useVoice({ onExit, startModel: false })
  const { conversation, state, status, provider, preferences } = voice
  const [models, setModels] = useState<string[]>([])
  const [draft, setDraft] = useState('')
  const [modelError, setModelError] = useState<string | null>(null)
  const providerId = provider?.id ?? null

  useEffect(() => {
    setModels([])
    setModelError(null)
    if (!providerId) return
    let over = false
    listAiModels(providerId)
      .then((next) => {
        if (!over) setModels(next)
      })
      .catch((reason: unknown) => {
        if (!over) setModelError(errorMessage(reason))
      })
    return () => {
      over = true
    }
  }, [providerId])

  useEffect(
    () => () => {
      void conversation.stop()
    },
    [conversation],
  )

  const applied = (updated: VoiceStatus) => {
    voice.setStatus(updated)
    void voice.reload()
  }

  const changeModel = async (model: string) => {
    if (!provider) return
    try {
      const updated = await saveAiProvider({
        id: provider.id,
        name: provider.name,
        kind: provider.kind,
        baseUrl: provider.baseUrl,
        model,
        timeoutMs: provider.timeoutMs,
        contextTokens: provider.contextTokens,
        isDefault: provider.isDefault,
      })
      voice.setProviders((current) =>
        current.map((item) => (item.id === updated.id ? updated : item)),
      )
    } catch (reason) {
      setModelError(errorMessage(reason))
    }
  }

  const isListening = state.status !== 'off' && state.status !== 'paused'
  const canListen = status?.sttConfigured ?? false
  const error = state.error ?? voice.loadError ?? modelError
  const send = () => {
    void conversation.type(draft)
  }

  return (
    <section className="voice-mode" aria-label="Voice assistant">
      <header className="voice-mode-header">
        <div>
          <h1>Voice setup</h1>
          <p className="voice-setup-hint">
            Talk to Elucid anywhere on this computer, with or without an open project.
          </p>
        </div>
        <div className="voice-mode-header-actions">
          {onOpenModels ? (
            <Button type="button" variant="outline" onClick={onOpenModels}>
              Models &amp; AI
            </Button>
          ) : null}
          <Button type="button" variant="outline" onClick={onExit}>
            Project mode
          </Button>
          {onStart ? (
            <Button type="button" onClick={onStart} disabled={status !== null && !canListen}>
              Start voice mode
            </Button>
          ) : null}
        </div>
      </header>

      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">On this computer</p>
          <h2 className="section-title">Ears and voice</h2>
        </div>
        <div className="voice-models-grid">
          <TinyAsrModelCard onApplied={applied} />
          <FastVoiceCard onApplied={applied} />
        </div>
      </div>

      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Answers</p>
          <h2 className="section-title">Which model answers questions</h2>
        </div>
        <div className="voice-mode-grid">
          <label>
            AI provider
            <select
              className="control-input"
              value={providerId ?? ''}
              onChange={(event) => voice.setProviderId(event.target.value || null)}
            >
              <option value="">Choose provider</option>
              {voice.providers.map((item) => (
                <option key={item.id} value={item.id}>
                  {providerLabel(item)}
                </option>
              ))}
            </select>
            {onOpenModels ? (
              <button type="button" className="ai-inline-button" onClick={onOpenModels}>
                Connect a paid API or local model…
              </button>
            ) : null}
          </label>
          <label>
            Model
            <select
              className="control-input"
              value={provider?.model ?? ''}
              onChange={(event) => void changeModel(event.target.value)}
              disabled={!provider}
            >
              {models.length > 0 ? (
                models.map((item) => (
                  <option key={item} value={item}>
                    {item}
                  </option>
                ))
              ) : (
                <option value={provider?.model ?? ''}>{provider?.model || 'Default'}</option>
              )}
            </select>
          </label>
          <label>
            <input
              type="checkbox"
              checked={preferences.speak}
              onChange={(event) => voice.changePreferences({ speak: event.target.checked })}
            />
            Speak answers
          </label>
          <label>
            <input
              type="checkbox"
              checked={voice.includeScreen}
              onChange={(event) => void voice.setIncludeScreen(event.target.checked)}
            />
            Look at the screen when a question is about it (vision models)
          </label>
          <label>
            <input
              type="checkbox"
              checked={preferences.consentRemote}
              onChange={(event) =>
                voice.changePreferences({ consentRemote: event.target.checked })
              }
            />
            Allow remote speech and AI APIs until Elucid closes
          </label>
        </div>
      </div>

      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Try it</p>
          <h2 className="section-title">Say it or type it</h2>
        </div>
        <div className="voice-try">
          <ul className="voice-examples" aria-label="Examples">
            {EXAMPLES.map((example) => (
              <li key={example}>
                <button type="button" onClick={() => setDraft(example)}>
                  {example}
                </button>
              </li>
            ))}
          </ul>
          <label>
            Transcript or type a command
            <textarea
              className="control-input"
              value={isListening && state.heard ? state.heard : draft}
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' && !event.shiftKey) {
                  event.preventDefault()
                  send()
                }
              }}
            />
          </label>
          <div className="voice-mode-controls">
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => conversation.toggleListening()}
              disabled={!canListen}
            >
              {isListening ? 'Stop listening' : 'Start listening'}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => conversation.halt()}
            >
              Stop
            </Button>
            <Button type="button" size="sm" onClick={send}>
              Send
            </Button>
          </div>
          {state.approval ? (
            <div className="voice-approval" role="alertdialog" aria-label="Approval required">
              <p>
                Approve this action: <strong>{state.approval.summary}</strong>
              </p>
              <Button type="button" onClick={() => void conversation.decide('approve')}>
                Approve
              </Button>
              <Button
                type="button"
                variant="outline"
                onClick={() => void conversation.decide('deny')}
              >
                Deny
              </Button>
            </div>
          ) : null}
          {state.needsConsent && provider ? (
            <div className="voice-approval" role="alertdialog" aria-label="Consent required">
              <p>Send what you say to {provider.name}? It runs outside this computer.</p>
              <Button type="button" onClick={voice.allowRemote}>
                Allow until Elucid closes
              </Button>
            </div>
          ) : null}
          {error ? <p role="alert">{error}</p> : null}
          {state.note ? <p className="voice-note-line">{state.note}</p> : null}
          {state.answer ? (
            <div className="voice-answer" aria-live="polite">
              <h2>Answer</h2>
              <p>{state.answer}</p>
            </div>
          ) : null}
          <p className="agent-hint" role="status">
            {canListen
              ? `Speech: ${status?.sttLocal ? 'on this computer' : 'remote'} · ${STATE[state.status]}`
              : 'Download TinyASR above, or set a speech endpoint, to talk.'}
            {state.answeredMs === null
              ? ''
              : ` · first word after ${(state.answeredMs / 1000).toFixed(1)} s`}
          </p>
        </div>
      </div>

      <details className="voice-advanced">
        <summary>Local all-in-one model: MiniCPM-o 5.5 (24 GB)</summary>
        <OmniVoiceModelCard
          onApplied={(updated) => {
            voice.setStatus(updated)
            void voice.reload(updated.settings.sttBaseUrl)
          }}
        />
      </details>
      <p className="agent-hint">
        Opening apps and sites, sound, media keys, workspaces and the time work without any model.
        Everything else asks before it acts. Say “stop”, talk over the answer, or press Esc twice.
      </p>
    </section>
  )
}
