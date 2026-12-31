import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { FormEvent } from 'react'
import { Check, Copy, Eye, EyeOff, History, Keyboard, Mic, MicOff, RotateCcw, Settings, Square, Video, VideoOff, X } from 'lucide-react'
import { onScheduleFired } from '../api'
import { speakableText } from '../voice'
import type { ConversationStatus } from './conversation'
import { newestWords } from './runtime'
import { useVoice } from './useVoice'
import { setVoiceWindowHeight } from './voiceWindow'

const BAR_HEIGHT = 56
/** An answer stays readable this long after it has been read aloud. */
const ANSWER_STAYS_MS = 8_000

const LABELS: Record<ConversationStatus, string> = {
  off: 'Off',
  starting: 'Opening the microphone…',
  listening: 'Listening',
  hearing: 'Listening',
  thinking: 'Thinking…',
  approval: 'Waiting for your yes or no',
  speaking: 'Speaking',
  paused: 'Paused',
  dormant: 'Waiting for the wake word',
}

export function VoiceBar({ onExit, onSetup }: { onExit: () => void; onSetup?: () => void }) {
  const voice = useVoice({ onExit, startModel: true })
  const { conversation, state, status, provider, startingModel } = voice
  const [typing, setTyping] = useState(false)
  const [draft, setDraft] = useState('')
  const [isAnswerOld, setIsAnswerOld] = useState(false)
  const [isPointed, setIsPointed] = useState(false)
  const [copied, setCopied] = useState(false)
  const [showHistory, setShowHistory] = useState(false)
  const [copiedTurnId, setCopiedTurnId] = useState<string | null>(null)
  const [historyCursor, setHistoryCursor] = useState(-1)
  const orb = useRef<HTMLSpanElement>(null)
  const card = useRef<HTMLDivElement>(null)

  const canListen = status?.sttConfigured ?? false
  // A recognizer of its own hears at once; one that is part of the local model
  // has to wait for it.
  const waitsForModel = startingModel && status?.settings?.sttEngine !== 'tinyasr'
  useEffect(() => {
    if (!canListen || waitsForModel) return
    void conversation.start()
    return () => {
      void conversation.stop()
    }
  }, [canListen, waitsForModel, conversation])

  useEffect(
    () =>
      conversation.onLevel((level) => {
        orb.current?.style.setProperty('--level', level.toFixed(2))
      }),
    [conversation],
  )

  // A reminder that was set for later shows up as an answer.
  useEffect(() => {
    let off: (() => void) | null = null
    let gone = false
    void onScheduleFired((fired) => conversation.notice(fired.message))
      .then((stop) => {
        if (gone) stop()
        else off = stop
      })
      .catch(() => undefined)
    return () => {
      gone = true
      off?.()
    }
  }, [conversation])

  const error = state.error ?? voice.loadError
  const isAnswering = state.status === 'thinking' || state.status === 'speaking'
  useEffect(() => {
    setIsAnswerOld(false)
    if (!state.answer || isAnswering) return
    const timer = window.setTimeout(() => setIsAnswerOld(true), ANSWER_STAYS_MS)
    return () => window.clearTimeout(timer)
  }, [state.answer, isAnswering])

  const answer = state.answer && (!isAnswerOld || isPointed) ? speakableText(state.answer) : ''
  const hasCard = Boolean(state.approval || state.needsConsent || error || answer || voice.includeCamera || (showHistory && state.history.length > 0))
  useLayoutEffect(() => {
    const el = card.current
    const update = () => {
      const height = hasCard && el ? el.offsetHeight : 0
      void setVoiceWindowHeight(BAR_HEIGHT + height)
    }
    update()
    if (!hasCard || !el || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(update)
    observer.observe(el)
    return () => observer.disconnect()
  }, [hasCard, answer, error, state.approval, state.needsConsent, voice.includeCamera, voice.cameraPreview?.capturedAtMs, showHistory, state.history.length])

  // Escape closes typing mode; double-Escape stops everything cleanly.
  useEffect(() => {
    let before = 0
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      if (typing) {
        setTyping(false)
        return
      }
      if (showHistory) {
        setShowHistory(false)
        return
      }
      if (state.approval) {
        void conversation.decide('deny')
        return
      }
      if (event.timeStamp - before < 600) conversation.halt()
      before = event.timeStamp
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [conversation, typing, showHistory, state.approval])

  const submit = (event: FormEvent) => {
    event.preventDefault()
    const text = draft
    setDraft('')
    void conversation.type(text)
  }

  const isPaused = state.status === 'paused' || state.status === 'off'
  const isBusy = isAnswering || state.status === 'approval'
  const label =
    status && !canListen
      ? 'Speech is not set up yet'
      : waitsForModel
        ? 'Starting the local model…'
        : startingModel && state.status === 'thinking'
          ? 'Starting the local model…'
          : state.status === 'dormant' && state.wakeWord
            ? `Say “${state.wakeWord}”`
            : state.status === 'thinking' && state.activity
              ? state.activity
              : LABELS[state.status]
  const said = state.heard || state.note

  return (
    <div
      className="voice-shell"
      onMouseEnter={() => setIsPointed(true)}
      onMouseLeave={() => setIsPointed(false)}
    >
      <header className="voice-bar" aria-label="Voice mode" data-status={state.status}>
        <span ref={orb} className="voice-orb" aria-hidden="true">
          <span />
        </span>
        {typing ? (
          <form className="voice-bar-form" onSubmit={submit}>
            <input
              autoFocus
              value={draft}
              onChange={(event) => {
                setHistoryCursor(-1)
                setDraft(event.target.value)
              }}
              onKeyDown={(event) => {
                if (event.key === 'ArrowUp' && state.history.length > 0) {
                  event.preventDefault()
                  const next = Math.min(historyCursor + 1, state.history.length - 1)
                  setHistoryCursor(next)
                  setDraft(state.history[next].said)
                } else if (event.key === 'ArrowDown' && historyCursor >= 0) {
                  event.preventDefault()
                  const next = historyCursor - 1
                  setHistoryCursor(next)
                  setDraft(next < 0 ? '' : state.history[next].said)
                }
              }}
              placeholder="Type a command or question (↑ for history)"
              aria-label="Type a command"
              autoComplete="off"
              spellCheck={false}
            />
            {isBusy ? <span className="voice-typing-status">{label}</span> : null}
          </form>
        ) : (
          <div className="voice-bar-text">
            <p className={said ? 'voice-said' : 'voice-said is-idle'} title={said || undefined}>
              {(state.status === 'hearing' ? newestWords(said) : said) ||
                (isPaused
                  ? 'Press the microphone to talk'
                  : state.status === 'dormant' && state.wakeWord
                    ? `Waiting for “${state.wakeWord}”`
                    : 'Say something')}
            </p>
            <p className="voice-label" role="status">
              {label}
              {state.note && state.note !== said ? (
                <span className="voice-note"> · {state.note}</span>
              ) : null}
              {state.answeredMs !== null && !isAnswering ? (
                <span className="voice-latency">
                  {' '}
                  · {(state.answeredMs / 1000).toFixed(1)}s
                </span>
              ) : null}
            </p>
          </div>
        )}
        <div className="voice-bar-actions">
          {isBusy ? (
            <button
              type="button"
              className="topbar-action"
              onClick={() => conversation.halt()}
              aria-label="Stop agent"
              title="Stop (or say “stop”)"
            >
              <Square size={14} aria-hidden="true" />
            </button>
          ) : null}
          {status && !canListen && onSetup ? (
            <button type="button" className="voice-setup-button" onClick={onSetup}>
              Set up speech
            </button>
          ) : (
            <button
              type="button"
              className={`topbar-action${isPaused ? '' : ' is-active'}`}
              onClick={() => conversation.toggleListening()}
              aria-label={isPaused ? 'Start listening' : 'Pause listening'}
              aria-pressed={!isPaused}
              title={isPaused ? 'Listen again' : 'Turn the microphone off'}
            >
              {isPaused ? (
                <MicOff size={16} aria-hidden="true" />
              ) : (
                <Mic size={16} aria-hidden="true" />
              )}
            </button>
          )}
          {state.history.length > 0 ? (
            <button
              type="button"
              className={`topbar-action${showHistory ? ' is-active' : ''}`}
              onClick={() => setShowHistory((current) => !current)}
              aria-label="Recent voice history"
              aria-pressed={showHistory}
              title={`Recent voice history (${state.history.length})`}
            >
              <History size={15} aria-hidden="true" />
            </button>
          ) : null}
          <button
            type="button"
            className={`topbar-action${typing ? ' is-active' : ''}`}
            onClick={() => setTyping((current) => !current)}
            aria-label="Type instead"
            aria-pressed={typing}
            title="Type instead"
          >
            <Keyboard size={16} aria-hidden="true" />
          </button>
          <button
            type="button"
            className={`topbar-action${voice.includeScreen ? ' is-active' : ''}`}
            onClick={() => void voice.setIncludeScreen(!voice.includeScreen)}
            aria-label={voice.includeScreen ? 'Stop looking at the screen' : 'Look at the screen'}
            aria-pressed={voice.includeScreen}
            title={
              voice.includeScreen
                ? 'Elucid looks when you ask about the screen'
                : 'Let Elucid look when you ask about the screen'
            }
          >
            {voice.includeScreen ? (
              <Eye size={16} aria-hidden="true" />
            ) : (
              <EyeOff size={16} aria-hidden="true" />
            )}
          </button>
          <button
            type="button"
            className={`topbar-action${voice.includeCamera ? ' is-active is-live-cam' : ''}`}
            onClick={() => void voice.setIncludeCamera(!voice.includeCamera)}
            aria-label={voice.includeCamera ? 'Stop live camera' : 'Start live camera vision'}
            aria-pressed={voice.includeCamera}
            title={
              voice.includeCamera
                ? 'Live camera ON: Elucid sees your webcam in real time'
                : 'Start live camera so Elucid sees what you hold up in real time'
            }
          >
            {voice.includeCamera ? (
              <Video size={16} aria-hidden="true" />
            ) : (
              <VideoOff size={16} aria-hidden="true" />
            )}
          </button>
          {onSetup ? (
            <button
              type="button"
              className="topbar-action"
              onClick={onSetup}
              aria-label="Voice settings"
              title={
                provider ? `Voice settings · ${provider.name} · ${provider.model}` : 'Voice settings'
              }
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
      </header>
      {hasCard ? (
        <div ref={card} className="voice-card">
          {state.approval ? (
            <div className="voice-ask" role="alertdialog" aria-label="Approval required">
              <div className="voice-ask-body">
                <div className="voice-ask-head">
                  {state.approval.tool ? (
                    <span className="voice-tool-badge">
                      {state.approval.tool.replace(/_/g, ' ')}
                    </span>
                  ) : null}
                  <p title={state.approval.summary}>{state.approval.summary}</p>
                </div>
                {state.approval.detail && state.approval.detail !== state.approval.summary ? (
                  <code className="voice-ask-detail">{state.approval.detail}</code>
                ) : null}
              </div>
              <div className="voice-ask-actions">
                <button type="button" onClick={() => void conversation.decide('deny')}>
                  Deny
                </button>
                <button
                  type="button"
                  className="is-primary"
                  onClick={() => void conversation.decide('approve')}
                >
                  Approve
                </button>
              </div>
            </div>
          ) : null}
          {state.needsConsent && provider ? (
            <div className="voice-ask" role="alertdialog" aria-label="Consent required">
              <p>Send what you say to {provider.name}? It runs outside this computer.</p>
              <button type="button" onClick={() => conversation.halt()}>
                No
              </button>
              <button type="button" className="is-primary" onClick={voice.allowRemote}>
                Allow until Elucid closes
              </button>
            </div>
          ) : null}
          {error ? (
            <p className="voice-problem" role="alert">
              <span>{error}</span>
              {onSetup && !provider ? (
                <button type="button" onClick={onSetup}>
                  Connect a model
                </button>
              ) : null}
            </p>
          ) : null}
          {answer ? (
            <div className="voice-reply-row">
              <p className="voice-reply" aria-live="polite">
                {answer}
              </p>
              <button
                type="button"
                className="voice-copy-button"
                aria-label={copied ? 'Copied answer' : 'Copy answer'}
                title={copied ? 'Copied' : 'Copy answer'}
                onClick={() => {
                  void navigator.clipboard?.writeText(answer).catch(() => undefined)
                  setCopied(true)
                  window.setTimeout(() => setCopied(false), 1500)
                }}
              >
                {copied ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
              </button>
            </div>
          ) : null}
          {voice.includeCamera ? (
            <div className="voice-camera-card" aria-label="Live camera feed">
              <div className="voice-camera-thumb-wrap">
                {voice.cameraPreview ? (
                  <>
                    <img
                      src={voice.cameraPreview.dataUrl}
                      alt="Live webcam feed"
                      className="voice-camera-thumb"
                    />
                    <span className="voice-camera-live-pill" aria-hidden="true">
                      <span className="voice-camera-live-dot" />
                      Live
                    </span>
                  </>
                ) : (
                  <div className="voice-camera-placeholder">
                    {voice.cameraBusy ? 'Starting video…' : 'Camera live'}
                  </div>
                )}
              </div>
              <div className="voice-camera-meta">
                <div className="voice-camera-head">
                  <span className="voice-camera-title">
                    {voice.cameraPreview?.deviceName ?? 'Live camera'}
                  </span>
                  <button
                    type="button"
                    className={`voice-camera-snap${voice.liveDescribe ? ' is-on' : ''}`}
                    aria-pressed={voice.liveDescribe}
                    onClick={() => voice.setLiveDescribe((on) => !on)}
                    title="Automatically describe in real time whenever what you show changes"
                  >
                    {voice.liveDescribe ? 'Live describe: On' : 'Live describe: Off'}
                  </button>
                </div>
                <div className="voice-camera-chips">
                  <button
                    type="button"
                    className="voice-camera-chip"
                    onClick={() =>
                      void conversation.type(
                        'Describe what I am showing to the camera right now.',
                      )
                    }
                  >
                    Describe now
                  </button>
                  <button
                    type="button"
                    className="voice-camera-chip"
                    onClick={() =>
                      void conversation.type(
                        'Turn this diagram or sketch from the live camera into working code or a clean Mermaid diagram.',
                      )
                    }
                  >
                    Turn into code
                  </button>
                  <button
                    type="button"
                    className="voice-camera-chip"
                    onClick={() =>
                      void conversation.type(
                        'Extract all notes and items from what I am holding up to the camera and save them to ~/camera-notes.md.',
                      )
                    }
                  >
                    Save notes
                  </button>
                </div>
              </div>
            </div>
          ) : null}
          {showHistory && state.history.length > 0 ? (
            <div className="voice-history" aria-label="Recent voice history">
              <div className="voice-history-head">
                <span>Recent ({state.history.length})</span>
              </div>
              <ul className="voice-history-list">
                {state.history.map((turn) => (
                  <li key={turn.id} className="voice-history-item">
                    <div className="voice-history-copy">
                      <p className="voice-history-said">{turn.said}</p>
                      <p className="voice-history-reply">{turn.reply}</p>
                    </div>
                    <div className="voice-history-actions">
                      <button
                        type="button"
                        className="voice-copy-button"
                        aria-label="Run again"
                        title="Run again"
                        onClick={() => {
                          setShowHistory(false)
                          void conversation.type(turn.said)
                        }}
                      >
                        <RotateCcw size={12} aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        className="voice-copy-button"
                        aria-label={copiedTurnId === turn.id ? 'Copied' : 'Copy reply'}
                        title={copiedTurnId === turn.id ? 'Copied' : 'Copy reply'}
                        onClick={() => {
                          void navigator.clipboard?.writeText(turn.reply).catch(() => undefined)
                          setCopiedTurnId(turn.id)
                          window.setTimeout(
                            () => setCopiedTurnId((cur) => (cur === turn.id ? null : cur)),
                            1500,
                          )
                        }}
                      >
                        {copiedTurnId === turn.id ? (
                          <Check size={12} aria-hidden="true" />
                        ) : (
                          <Copy size={12} aria-hidden="true" />
                        )}
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}
