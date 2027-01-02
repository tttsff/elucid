import { useCallback, useEffect, useState } from 'react'
import {
  cancelVoiceIdEnrollment,
  finishVoiceIdEnrollment,
  getComputerCapabilities,
  getVoiceIdStatus,
  listAiModels,
  addRoutine,
  listRoutines,
  listSchedules,
  removeRoutine,
  prepareVoiceIdModel,
  removeSchedule,
  resetVoiceId,
  saveAiProvider,
  setVoiceIdEnabled,
  setVoiceSettings,
  startVoiceIdEnrollment,
} from '../api'
import { FastVoiceCard } from '../components/FastVoiceCard'
import { OmniVoiceModelCard } from '../components/OmniVoiceModelCard'
import { TinyAsrModelCard } from '../components/TinyAsrModelCard'
import { Button } from '../components/ui/button'
import type { ComputerCapabilities, VoiceRoutine, Schedule, VoiceIdStatus, VoiceSettings, VoiceStatus } from '../types'
import { errorMessage } from './conversation'
import type { ConversationStatus } from './conversation'
import { providerLabel } from './runtime'
import { useVoice } from './useVoice'

const EXAMPLES = [
  'Open YouTube and find a video about sourdough',
  'Set the volume to 40',
  'What is on my screen?',
  'In the background, read example.com',
  'In 20 minutes, remind me to stretch',
  'Vad är klockan?',
]

const VOICE_PROMPTS = [
  'Elucid listens when I say its name, and answers me out loud.',
  'The quick brown fox jumps over the lazy dog.',
  'On a quiet morning by the water, the city wakes slowly.',
]

const WEEKDAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday']

function scheduleWhen(schedule: Schedule): string {
  const pad = (value: number) => String(value).padStart(2, '0')
  const time =
    schedule.hour !== null
      ? `${pad(schedule.hour)}:${pad(schedule.minute ?? 0)}`
      : `in ${schedule.delayMinutes ?? 0} min`
  switch (schedule.repeat) {
    case 'daily':
      return `Every day at ${time}`
    case 'weekdays':
      return `Weekdays at ${time}`
    case 'weekly':
      return `Every ${WEEKDAYS[(schedule.weekday ?? 1) - 1]} at ${time}`
    default:
      return schedule.hour !== null ? `Once at ${time}` : `Once ${time}`
  }
}

const STATE: Record<ConversationStatus, string> = {
  off: 'not listening',
  starting: 'opening the microphone',
  listening: 'listening',
  hearing: 'hearing you',
  thinking: 'thinking',
  approval: 'waiting for a yes or no',
  speaking: 'speaking',
  paused: 'paused',
  dormant: 'waiting for the wake word',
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
  const [codingModels, setCodingModels] = useState<string[]>([])
  const [draft, setDraft] = useState('')
  const [modelError, setModelError] = useState<string | null>(null)
  const [setupError, setSetupError] = useState<string | null>(null)
  const [wakeDraft, setWakeDraft] = useState('elucid')
  const [voiceId, setVoiceId] = useState<VoiceIdStatus | null>(null)
  const [voiceIdBusy, setVoiceIdBusy] = useState<string | null>(null)
  const [enrolling, setEnrolling] = useState(false)
  const [voiceIdNote, setVoiceIdNote] = useState<string | null>(null)
  const [schedules, setSchedules] = useState<Schedule[]>([])
  const [schedulesError, setSchedulesError] = useState<string | null>(null)
  const [caps, setCaps] = useState<ComputerCapabilities | null>(null)
  const [routines, setRoutines] = useState<VoiceRoutine[]>([])
  const [routineTrigger, setRoutineTrigger] = useState('')
  const [routineSteps, setRoutineSteps] = useState('')
  const [routinesError, setRoutinesError] = useState<string | null>(null)
  const providerId = provider?.id ?? null

  const settings = status?.settings
  const codingProviderId = settings?.codingProviderId ?? ''
  const codingProvider = voice.providers.find((item) => item.id === codingProviderId) ?? null
  const codingModelValue = settings?.codingModel || codingProvider?.model || ''
  const wakeWord = settings?.wakeWord ?? ''
  const wakeEnabled = wakeWord !== ''
  useEffect(() => {
    if (wakeEnabled) setWakeDraft(wakeWord)
  }, [wakeEnabled, wakeWord])

  const reloadVoiceId = useCallback(async () => {
    try {
      setVoiceId(await getVoiceIdStatus())
    } catch (reason) {
      setSetupError(errorMessage(reason))
    }
  }, [])

  const reloadSchedules = useCallback(async () => {
    try {
      setSchedules(await listSchedules())
      setSchedulesError(null)
    } catch (reason) {
      setSchedulesError(errorMessage(reason))
    }
  }, [])

  useEffect(() => {
    void reloadVoiceId()
    void reloadSchedules()
    void getComputerCapabilities().then(setCaps).catch(() => setCaps(null))
    void listRoutines().then(setRoutines).catch(() => setRoutines([]))
  }, [reloadVoiceId, reloadSchedules])

  useEffect(() => {
    if (voiceId?.model !== 'downloading') return
    const timer = window.setInterval(() => void reloadVoiceId(), 1_000)
    return () => window.clearInterval(timer)
  }, [voiceId?.model, reloadVoiceId])

  const updateSettings = async (change: Partial<VoiceSettings>) => {
    if (!status) return
    setSetupError(null)
    try {
      voice.setStatus(await setVoiceSettings({ ...status.settings, ...change }))
    } catch (reason) {
      setSetupError(errorMessage(reason))
    }
  }

  const downloadVoiceId = async () => {
    setVoiceIdBusy('model')
    setVoiceIdNote(null)
    setSetupError(null)
    try {
      setVoiceId(await prepareVoiceIdModel())
    } catch (reason) {
      setSetupError(errorMessage(reason))
      void reloadVoiceId()
    } finally {
      setVoiceIdBusy(null)
    }
  }

  const recordVoiceId = async () => {
    if (enrolling) {
      setVoiceIdBusy('finish')
      try {
        const result = await finishVoiceIdEnrollment()
        setVoiceId(result.status)
        setEnrolling(false)
        setVoiceIdNote(
          result.tooShort
            ? 'I did not hear enough speech. Try the sentence again.'
            : result.status.enrolled
              ? 'Voice ID is ready. Only your voice is followed now.'
              : `Sentence ${result.status.samples} of ${result.status.required} saved.`,
        )
      } catch (reason) {
        setSetupError(errorMessage(reason))
        setEnrolling(false)
      } finally {
        setVoiceIdBusy(null)
      }
      return
    }
    setVoiceIdBusy('start')
    setVoiceIdNote(null)
    setSetupError(null)
    try {
      await conversation.stop()
      await startVoiceIdEnrollment()
      setEnrolling(true)
    } catch (reason) {
      setSetupError(errorMessage(reason))
    } finally {
      setVoiceIdBusy(null)
    }
  }

  const cancelVoiceId = async () => {
    setEnrolling(false)
    await cancelVoiceIdEnrollment().catch(() => undefined)
  }

  const forgetVoiceId = async () => {
    setVoiceIdBusy('reset')
    try {
      setVoiceId(await resetVoiceId())
      setVoiceIdNote('Your voice has been forgotten.')
    } catch (reason) {
      setSetupError(errorMessage(reason))
    } finally {
      setVoiceIdBusy(null)
    }
  }

  const toggleVoiceId = async (enabled: boolean) => {
    setVoiceIdBusy('toggle')
    try {
      setVoiceId(await setVoiceIdEnabled(enabled))
    } catch (reason) {
      setSetupError(errorMessage(reason))
    } finally {
      setVoiceIdBusy(null)
    }
  }

  const deleteSchedule = async (id: string) => {
    try {
      await removeSchedule(id)
      await reloadSchedules()
    } catch (reason) {
      setSchedulesError(errorMessage(reason))
    }
  }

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

  useEffect(() => {
    setCodingModels([])
    if (!codingProviderId) return
    let over = false
    listAiModels(codingProviderId)
      .then((next) => {
        if (!over) setCodingModels(next)
      })
      .catch(() => undefined)
    return () => {
      over = true
    }
  }, [codingProviderId])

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
    void conversation.type(draft).then(() => window.setTimeout(() => void reloadSchedules(), 300))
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
          <p className="section-kicker">Coding tasks</p>
          <h2 className="section-title">Delegate coding to another model</h2>
        </div>
        <div className="voice-mode-grid">
          <label>
            Coding model
            <select
              className="control-input"
              value={codingProviderId}
              onChange={(event) => {
                const id = event.target.value
                const chosen = voice.providers.find((item) => item.id === id)
                void updateSettings({ codingProviderId: id, codingModel: chosen?.model ?? '' })
              }}
            >
              <option value="">Off — use the voice model</option>
              {voice.providers.map((item) => (
                <option key={item.id} value={item.id}>
                  {providerLabel(item)}
                </option>
              ))}
            </select>
            {onOpenModels ? (
              <button type="button" className="ai-inline-button" onClick={onOpenModels}>
                Connect a local or paid coding model…
              </button>
            ) : null}
          </label>
          <label>
            Model
            <select
              className="control-input"
              value={codingModelValue}
              onChange={(event) => void updateSettings({ codingModel: event.target.value })}
              disabled={!codingProvider}
            >
              {codingModels.length > 0 ? (
                <>
                  {codingModels.includes(codingModelValue) ? null : (
                    <option value={codingModelValue}>{codingModelValue || 'Default'}</option>
                  )}
                  {codingModels.map((item) => (
                    <option key={item} value={item}>
                      {item}
                    </option>
                  ))}
                </>
              ) : (
                <option value={codingProvider?.model ?? ''}>
                  {codingProvider?.model || 'Default'}
                </option>
              )}
            </select>
          </label>
          <p className="ai-muted voice-coding-note">
            When you ask Elucid to write or change code in an open project, the voice model can
            hand the task to this model. It reads and edits files and runs commands with your
            approval. Local models stay on this computer; API models need the remote consent above.
          </p>
        </div>
      </div>

      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Hands-free</p>
          <h2 className="section-title">Wake word and voice ID</h2>
        </div>
        <div className="voice-models-grid">
          <div className="omni-model" aria-label="Wake word">
            <div className="omni-model-block">
              <div className="omni-model-block-head">
                <div>
                  <h3 className="omni-model-title">Wake word</h3>
                  <p className="omni-model-subtitle">
                    Say the word once, then keep talking without it
                  </p>
                </div>
              </div>
              <label className="voice-check">
                <input
                  type="checkbox"
                  checked={wakeEnabled}
                  disabled={!status}
                  onChange={(event) =>
                    void updateSettings({
                      wakeWord: event.target.checked ? wakeDraft.trim() || 'elucid' : '',
                    })
                  }
                />
                Wait for my wake word
              </label>
              <div className="voice-wake-row">
                <label>
                  Wake word
                  <input
                    className="control-input"
                    value={wakeDraft}
                    disabled={!wakeEnabled || !status}
                    placeholder="elucid"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) => setWakeDraft(event.target.value)}
                    onBlur={() => {
                      const next = wakeDraft.trim().toLowerCase() || 'elucid'
                      setWakeDraft(next)
                      if (wakeEnabled && next !== wakeWord) void updateSettings({ wakeWord: next })
                    }}
                  />
                </label>
                <label>
                  Keep listening
                  <select
                    className="control-input"
                    value={settings?.wakeMinutes ?? 5}
                    disabled={!wakeEnabled || !status}
                    onChange={(event) =>
                      void updateSettings({ wakeMinutes: Number(event.target.value) })
                    }
                  >
                    {[1, 2, 5, 10, 15, 30, 60].map((minutes) => (
                      <option key={minutes} value={minutes}>
                        {minutes} minute{minutes === 1 ? '' : 's'}
                      </option>
                    ))}
                  </select>
                </label>
              </div>
              <p className="agent-hint">
                Say “{wakeDraft.trim().toLowerCase() || 'elucid'}” to start; after that Elucid
                listens for {settings?.wakeMinutes ?? 5} minute
                {(settings?.wakeMinutes ?? 5) === 1 ? '' : 's'} without it. Say “sleep” to stop.
                Off: Elucid listens all the time.
              </p>
            </div>
          </div>
          <div className="omni-model" aria-label="Voice ID">
            <div className="omni-model-block">
              <div className="omni-model-block-head">
                <div>
                  <h3 className="omni-model-title">Voice ID</h3>
                  <p className="omni-model-subtitle">
                    Only follow your voice · optional, on this computer
                  </p>
                </div>
              </div>
              {!voiceId ? (
                <p className="agent-hint">Checking Voice ID…</p>
              ) : voiceId.model !== 'ready' ? (
                <>
                  <p className="agent-hint">
                    A 26 MB voice model learns your voice from three sentences. Only a small
                    number is stored, never the recordings.
                  </p>
                  {voiceId.model === 'downloading' ? (
                    <div className="search-model-progress" aria-live="polite">
                      <div
                        className="search-progress"
                        role="progressbar"
                        aria-label="Voice model download progress"
                        aria-valuemin={0}
                        aria-valuemax={voiceId.totalBytes}
                        aria-valuenow={Math.min(voiceId.bytesDownloaded, voiceId.totalBytes)}
                      >
                        <span
                          style={{
                            width: `${voiceId.totalBytes ? Math.round((voiceId.bytesDownloaded / voiceId.totalBytes) * 100) : 0}%`,
                          }}
                        />
                      </div>
                      <span>
                        {Math.round((voiceId.bytesDownloaded / Math.max(1, voiceId.totalBytes)) * 100)}%
                      </span>
                    </div>
                  ) : (
                    <div className="omni-model-actions">
                      <Button
                        type="button"
                        variant="secondary"
                        size="sm"
                        disabled={voiceIdBusy !== null}
                        onClick={() => void downloadVoiceId()}
                      >
                        {voiceIdBusy === 'model'
                          ? 'Downloading…'
                          : voiceId.model === 'failed'
                            ? 'Retry download'
                            : 'Download voice model'}
                      </Button>
                    </div>
                  )}
                  {voiceId.error ? (
                    <p className="search-banner is-error" role="alert">
                      {voiceId.error}
                    </p>
                  ) : null}
                </>
              ) : !voiceId.enrolled ? (
                <>
                  <p className="agent-hint">
                    Read three sentences aloud so Elucid can learn your voice.
                  </p>
                  <p className="voice-prompt">
                    <strong>
                      Sentence {Math.min(voiceId.samples + 1, voiceId.required)} of{' '}
                      {voiceId.required}:
                    </strong>{' '}
                    {VOICE_PROMPTS[Math.min(voiceId.samples, VOICE_PROMPTS.length - 1)]}
                  </p>
                  <div className="omni-model-actions">
                    <Button
                      type="button"
                      variant={enrolling ? 'outline' : 'secondary'}
                      size="sm"
                      disabled={voiceIdBusy !== null}
                      onClick={() => void recordVoiceId()}
                    >
                      {enrolling
                        ? voiceIdBusy === 'finish'
                          ? 'Saving…'
                          : 'Stop and save sentence'
                        : `Record sentence ${Math.min(voiceId.samples + 1, voiceId.required)}`}
                    </Button>
                    {enrolling ? (
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        onClick={() => void cancelVoiceId()}
                      >
                        Cancel
                      </Button>
                    ) : null}
                  </div>
                </>
              ) : (
                <>
                  <label className="voice-check">
                    <input
                      type="checkbox"
                      checked={voiceId.enabled}
                      disabled={voiceIdBusy !== null}
                      onChange={(event) => void toggleVoiceId(event.target.checked)}
                    />
                    Only follow my voice (commands, questions and yes/no)
                  </label>
                  <div className="omni-model-actions">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={voiceIdBusy !== null}
                      onClick={() => void forgetVoiceId()}
                    >
                      Forget my voice
                    </Button>
                  </div>
                  <p className="agent-hint">
                    A command is compared with your voice print; anything too unlike is ignored.
                  </p>
                </>
              )}
              {voiceIdNote ? (
                <p className="ai-success" role="status">
                  {voiceIdNote}
                </p>
              ) : null}
            </div>
          </div>
        </div>
        {setupError ? (
          <p className="search-banner is-error" role="alert">
            {setupError}
          </p>
        ) : null}
      </div>

      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Shortcuts</p>
          <h2 className="section-title">Voice routines</h2>
        </div>
        <p className="voice-setup-hint">
          Say “when I say good morning, open Firefox and open YouTube” to save a zero-latency
          shortcut, or add one below.
        </p>
        <form
          className="voice-routine-form"
          onSubmit={(event) => {
            event.preventDefault()
            const trigger = routineTrigger.trim()
            const steps = routineSteps
              .split(',')
              .map((step) => step.trim())
              .filter(Boolean)
            if (!trigger || steps.length === 0) return
            void addRoutine(trigger, steps)
              .then((saved) => {
                setRoutines((current) => [
                  ...current.filter((item) => item.trigger.toLowerCase() !== saved.trigger.toLowerCase()),
                  saved,
                ])
                setRoutineTrigger('')
                setRoutineSteps('')
                setRoutinesError(null)
              })
              .catch((reason: unknown) => setRoutinesError(errorMessage(reason)))
          }}
        >
          <input
            value={routineTrigger}
            onChange={(event) => setRoutineTrigger(event.target.value)}
            placeholder="When I say… (e.g. good morning)"
            aria-label="Routine trigger phrase"
          />
          <input
            value={routineSteps}
            onChange={(event) => setRoutineSteps(event.target.value)}
            placeholder="Steps separated by commas (e.g. open Firefox, volume 40)"
            aria-label="Routine steps"
          />
          <button type="submit" className="voice-setup-button">
            Add
          </button>
        </form>
        {routinesError ? (
          <p className="voice-problem" role="alert">
            {routinesError}
          </p>
        ) : null}
        {routines.length > 0 ? (
          <ul className="voice-schedules">
            {routines.map((routine) => (
              <li key={routine.id}>
                <span>
                  <strong>“{routine.trigger}”</strong> → {routine.steps.join(' · ')}
                </span>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    void removeRoutine(routine.id)
                      .then(() =>
                        setRoutines((current) => current.filter((item) => item.id !== routine.id)),
                      )
                      .catch((reason: unknown) => setRoutinesError(errorMessage(reason)))
                  }}
                >
                  Remove
                </Button>
              </li>
            ))}
          </ul>
        ) : null}
      </div>

      {caps ? (
        <div className="voice-mode-section">
          <div className="section-head">
            <p className="section-kicker">Computer control</p>
            <h2 className="section-title">What voice mode can do on this computer</h2>
          </div>
          <div className="voice-caps-grid">
            {[
              { label: 'Shell commands', ok: caps.shell, note: 'bash / sh' },
              { label: 'Any local file', ok: caps.localFiles, note: 'read & write' },
              { label: 'Keyboard & mouse', ok: caps.input, note: caps.inputBackend ?? 'unavailable' },
              { label: 'Window control', ok: caps.windowControl, note: 'focus, close, move' },
              { label: 'Clipboard', ok: caps.clipboard, note: 'read & write' },
              { label: 'Screen OCR', ok: caps.screenText, note: 'find & click text' },
              { label: 'Camera vision', ok: caps.camera, note: caps.cameraDevice ?? 'no webcam' },
            ].map((item) => (
              <div key={item.label} className={`voice-cap-pill${item.ok ? ' is-ready' : ''}`}>
                <span className="voice-cap-dot" aria-hidden="true" />
                <span className="voice-cap-label">{item.label}</span>
                <span className="voice-cap-note">{item.note}</span>
              </div>
            ))}
          </div>
        </div>
      ) : null}

      <div className="voice-mode-section">
        <div className="section-head">
          <p className="section-kicker">Later</p>
          <h2 className="section-title">Scheduled commands and reminders</h2>
        </div>
        <p className="agent-hint">
          Say “in 20 minutes, remind me to stretch”, “at 15:30 open the calendar” or “every
          weekday at 9, open YouTube”. On time, plain commands run and anything else becomes a
          notification (and is read aloud when voice mode is open).
        </p>
        {schedulesError ? (
          <p className="search-banner is-error" role="alert">
            {schedulesError}
          </p>
        ) : schedules.length === 0 ? (
          <p className="agent-hint">Nothing scheduled yet.</p>
        ) : (
          <ul className="voice-schedules">
            {schedules.map((schedule) => (
              <li key={schedule.id}>
                <div>
                  <strong>{scheduleWhen(schedule)}</strong>
                  <span>{schedule.command}</span>
                  <small>
                    Next: {new Date(schedule.nextAtMs).toLocaleString(undefined, {
                      weekday: 'short',
                      hour: '2-digit',
                      minute: '2-digit',
                    })}
                  </small>
                </div>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  aria-label={`Remove schedule: ${schedule.command}`}
                  onClick={() => void deleteSchedule(schedule.id)}
                >
                  Remove
                </Button>
              </li>
            ))}
          </ul>
        )}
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
