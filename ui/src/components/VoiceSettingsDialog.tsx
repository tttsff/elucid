import { Dialog } from '@base-ui/react/dialog'
import {
  Mic,
  Volume2,
  LoaderCircle,
  TriangleAlert,
  X,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import {
  getVoiceDevices,
  getVoiceStatus,
  setVoiceSettings,
} from '../api'
import { useDialogFocusReturn } from '../focusReturn'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type {
  VoiceInputDevice,
  VoiceLanguageMode,
  VoiceSettings,
  VoiceStatus,
} from '../types'

export type VoiceSettingsDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  onStatusChange?: (status: VoiceStatus) => void
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The voice settings could not be updated.'
}

function defaultSettings(): VoiceSettings {
  return {
    sttBaseUrl: '',
    sttModel: '',
    sttLanguageMode: 'none',
    sttLanguage: '',
    ttsBaseUrl: '',
    ttsModel: '',
    ttsVoice: '',
    ttsFormat: 'wav',
    inputBackend: 'auto',
    inputDevice: null,
    includeScreen: false,
    wakeWord: 'elucid',
    wakeMinutes: 5,
  }
}

function loopbackUrl(raw: string): boolean {
  try {
    const url = new URL(raw)
    const host = url.hostname.replace(/^\[|\]$/g, '').toLowerCase()
    return (
      host === 'localhost' ||
      host === '::1' ||
      /^127\.\d+\.\d+\.\d+$/.test(host)
    )
  } catch {
    return false
  }
}

function sourceLabel(url: string): string | null {
  if (!url.trim()) return null
  return loopbackUrl(url)
    ? 'Local endpoint — audio stays on this machine.'
    : 'Remote endpoint — explicit consent is required for every recording or reading.'
}

export function VoiceSettingsDialog({
  open,
  onOpenChange,
  onStatusChange,
}: VoiceSettingsDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [status, setStatus] = useState<VoiceStatus | null>(null)
  const [devices, setDevices] = useState<VoiceInputDevice[]>([])
  const [devicesError, setDevicesError] = useState<string | null>(null)
  const [form, setForm] = useState<VoiceSettings>(() => defaultSettings())
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const applyStatus = useCallback(
    (next: VoiceStatus) => {
      setStatus(next)
      setForm(next.settings)
      onStatusChange?.(next)
    },
    [onStatusChange],
  )

  useEffect(() => {
    if (!open) return
    let cancelled = false
    void getVoiceStatus()
      .then((next) => {
        if (!cancelled) applyStatus(next)
      })
      .catch((reason: unknown) => {
        if (!cancelled) setError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [applyStatus, open])

  useEffect(() => {
    if (!open) return
    let cancelled = false
    void getVoiceDevices(form.inputBackend)
      .then((next) => {
        if (!cancelled) {
          setDevices(next)
          setDevicesError(null)
        }
      })
      .catch((reason: unknown) => {
        if (!cancelled) {
          setDevices([])
          setDevicesError(errorMessage(reason))
        }
      })
    return () => {
      cancelled = true
    }
  }, [form.inputBackend, open])

  async function save() {
    if (saving) return
    setSaving(true)
    setError(null)
    setNotice(null)
    try {
      const next = await setVoiceSettings(form)
      applyStatus(next)
      setNotice(
        next.sttConfigured || next.ttsConfigured
          ? 'Voice settings saved.'
          : 'Voice settings saved. One endpoint is still unconfigured.',
      )
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setSaving(false)
    }
  }

  const loading = status === null && error === null
  const backendChoices = status?.inputBackends?.length
    ? status.inputBackends
    : [{ id: 'auto', label: 'Automatic (system default)' }]
  const missingBackend =
    form.inputBackend !== '' &&
    !backendChoices.some((backend) => backend.id === form.inputBackend)

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog voice-dialog"
          aria-label="Voice for agents"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Mic size={16} aria-hidden="true" /> Voice for agents
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Dictate into the agent composer and read final replies aloud. Audio is
                captured natively; no model is bundled and raw recordings are not
                written to disk.
              </Dialog.Description>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close voice settings"
            >
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <form
            className="voice-body"
            onSubmit={(event) => {
              event.preventDefault()
              void save()
            }}
          >
            <div className="web-access-warning">
              <TriangleAlert size={15} aria-hidden="true" />
              <div>
                <strong>Remote speech endpoints are a data path.</strong>
                <p>
                  A remote speech-to-text endpoint receives the raw recording; a
                  remote text-to-speech endpoint receives the reply text. Both
                  require explicit consent for each use. API keys are read from
                  Elucid&apos;s environment and never stored in the project.
                </p>
              </div>
            </div>

            <section className="voice-section" aria-label="Dictation">
              <div className="voice-section-head">
                <h3>
                  <Mic size={14} aria-hidden="true" /> Dictation
                </h3>
                <span>OpenAI-compatible /audio/transcriptions</span>
              </div>
              <div className="voice-grid">
                <label className="voice-field voice-field-wide">
                  <span>STT base URL</span>
                  <Input
                    aria-label="STT base URL"
                    value={form.sttBaseUrl}
                    placeholder="http://127.0.0.1:8099/v1"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        sttBaseUrl: event.target.value,
                      }))
                    }
                  />
                  <small>{sourceLabel(form.sttBaseUrl) ?? 'Not configured.'}</small>
                </label>
                <label className="voice-field">
                  <span>Model (optional)</span>
                  <Input
                    aria-label="STT model"
                    value={form.sttModel}
                    placeholder="server default"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        sttModel: event.target.value,
                      }))
                    }
                  />
                </label>
                <label className="voice-field">
                  <span>Language hint mode</span>
                  <select
                    aria-label="Language hint mode"
                    value={form.sttLanguageMode}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        sttLanguageMode: event.target.value as VoiceLanguageMode,
                      }))
                    }
                  >
                    <option value="none">None (server decides)</option>
                    <option value="language">language (singular)</option>
                    <option value="languages">languages (JSON array)</option>
                  </select>
                </label>
                <label className="voice-field voice-field-wide">
                  <span>
                    Language{form.sttLanguageMode === 'languages' ? ' array' : ''}
                  </span>
                  <Input
                    aria-label={
                      form.sttLanguageMode === 'languages'
                        ? 'Language array'
                        : 'Language'
                    }
                    value={form.sttLanguage}
                    disabled={form.sttLanguageMode === 'none'}
                    placeholder={
                      form.sttLanguageMode === 'languages'
                        ? '["sv","en"]'
                        : 'sv'
                    }
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        sttLanguage: event.target.value,
                      }))
                    }
                  />
                </label>
                <label className="voice-field voice-field-wide">
                  <span>Input backend</span>
                  <select
                    aria-label="Input backend"
                    value={form.inputBackend}
                    onChange={(event) => {
                      setForm((current) => ({
                        ...current,
                        inputBackend: event.target.value,
                        inputDevice: null,
                      }))
                      setDevices([])
                      setDevicesError(null)
                    }}
                  >
                    {missingBackend ? (
                      <option value={form.inputBackend}>
                        {form.inputBackend} (not currently available)
                      </option>
                    ) : null}
                    {backendChoices.map((backend) => (
                      <option key={backend.id} value={backend.id}>
                        {backend.label}
                      </option>
                    ))}
                  </select>
                  <small>
                    Automatic follows the system&apos;s preferred backend. Choose a
                    backend explicitly if the microphone is missing or disconnected.
                  </small>
                </label>
                <label className="voice-field voice-field-wide">
                  <span>Input device</span>
                  <select
                    aria-label="Input device"
                    value={form.inputDevice ?? ''}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        inputDevice: event.target.value || null,
                      }))
                    }
                  >
                    <option value="">System default</option>
                    {form.inputDevice &&
                    !devices.some((device) => device.name === form.inputDevice) ? (
                      <option value={form.inputDevice}>
                        {form.inputDevice} (not currently available)
                      </option>
                    ) : null}
                    {devices.map((device) => (
                      <option key={device.name} value={device.name}>
                        {device.name}
                        {device.default ? ' (default)' : ''} · {device.sampleRate} Hz ·{' '}
                        {device.channels} ch
                      </option>
                    ))}
                  </select>
                  {devicesError ? (
                    <small className="voice-warning">
                      Input devices could not be listed: {devicesError}
                    </small>
                  ) : devices.length === 0 ? (
                    <small>No input device was reported by the audio host.</small>
                  ) : null}
                </label>
              </div>
              <p className="voice-hint">
                API key: {status?.sttHasKey ? 'read from ENGINE_SPEECH_API_KEY' : 'not set'}. No API
                key is written to the project or database. Add a model only when the
                endpoint requires one.
              </p>
            </section>

            <section className="voice-section" aria-label="Read aloud">
              <div className="voice-section-head">
                <h3>
                  <Volume2 size={14} aria-hidden="true" /> Read aloud
                </h3>
                <span>OpenAI-compatible /audio/speech</span>
              </div>
              <div className="voice-grid">
                <label className="voice-field voice-field-wide">
                  <span>TTS base URL</span>
                  <Input
                    aria-label="TTS base URL"
                    value={form.ttsBaseUrl}
                    placeholder="http://127.0.0.1:8099/v1"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        ttsBaseUrl: event.target.value,
                      }))
                    }
                  />
                  <small>{sourceLabel(form.ttsBaseUrl) ?? 'Not configured.'}</small>
                </label>
                <label className="voice-field">
                  <span>Model (optional)</span>
                  <Input
                    aria-label="TTS model"
                    value={form.ttsModel}
                    placeholder="server default"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        ttsModel: event.target.value,
                      }))
                    }
                  />
                </label>
                <label className="voice-field">
                  <span>Voice (optional)</span>
                  <Input
                    aria-label="TTS voice"
                    value={form.ttsVoice}
                    placeholder="server default"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        ttsVoice: event.target.value,
                      }))
                    }
                  />
                </label>
                <label className="voice-field">
                  <span>Audio format</span>
                  <select
                    aria-label="Audio format"
                    value={form.ttsFormat}
                    onChange={(event) =>
                      setForm((current) => ({
                        ...current,
                        ttsFormat: event.target.value,
                      }))
                    }
                  >
                    <option value="wav">wav</option>
                    <option value="mp3">mp3</option>
                  </select>
                </label>
              </div>
              <p className="voice-hint">
                API key: {status?.ttsHasKey ? 'read from ENGINE_TTS_API_KEY' : 'not set'}. Read-aloud sends only
                final assistant prose, never tool output.
              </p>
            </section>

            {loading ? (
              <div className="voice-status" role="status">
                <LoaderCircle className="spin" size={14} aria-hidden="true" />
                Loading voice settings…
              </div>
            ) : null}
            {error ? (
              <p className="web-access-error" role="alert">
                {error}
              </p>
            ) : null}
            {notice ? (
              <p className="web-access-notice" role="status">
                {notice}
              </p>
            ) : null}

            <footer className="web-access-footer">
              <span>
                Dictation stays in the composer until you choose Insert. Nothing is
                sent to the agent automatically. Leaving the Agent tab cancels a
                recording.
              </span>
              <div className="web-access-actions">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={saving}
                  onClick={() => onOpenChange(false)}
                >
                  Cancel
                </Button>
                <Button type="submit" size="sm" disabled={loading || saving}>
                  {saving ? (
                    <LoaderCircle className="spin" size={13} aria-hidden="true" />
                  ) : null}
                  Save
                </Button>
              </div>
            </footer>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
