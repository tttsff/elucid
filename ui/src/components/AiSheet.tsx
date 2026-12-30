import { Dialog } from '@base-ui/react/dialog'
import {
  CircleAlert,
  Globe2,
  KeyRound,
  LoaderCircle,
  Monitor,
  RefreshCw,
  Settings2,
  Sparkles,
  Square,
  Trash2,
  X,
} from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useDialogFocusReturn } from '../focusReturn'
import {
  aiPreview,
  cancelAi,
  clearAiHistory,
  clearAiKey,
  deleteAiAnswer,
  deleteAiProvider,
  explainWithAi,
  getAiHistory,
  getAiProviders,
  listAiModels,
  saveAiProvider,
  setDefaultAiProvider,
  setAiKey,
  testAiProvider,
} from '../api'
import type {
  AiKeyStatus,
  AiProvider,
  AiProviderInput,
  AiProviderKind,
  AiSource,
  AiTarget,
} from '../types'

export type AiSheetProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  target: AiTarget | null
  valuesMode: boolean
  onOpenSource: (path: string, line: number) => void
  onProvidersChanged: () => void
  side?: boolean
}

type FormState = {
  id: string | null
  name: string
  kind: AiProviderKind
  baseUrl: string
  model: string
  timeoutMs: string
  contextTokens: string
  isDefault: boolean
}

const kindLabel: Record<AiProviderKind, string> = {
  open_ai_compatible: 'OpenAI-compatible / local',
  anthropic: 'Anthropic Messages',
  gemini: 'Google Gemini',
}

const kindDefaultUrl: Record<AiProviderKind, string> = {
  open_ai_compatible: 'http://127.0.0.1:11434/v1',
  anthropic: 'https://api.anthropic.com',
  gemini: 'https://generativelanguage.googleapis.com',
}

function emptyForm(): FormState {
  return {
    id: null,
    name: '',
    kind: 'open_ai_compatible',
    baseUrl: kindDefaultUrl.open_ai_compatible,
    model: '',
    timeoutMs: '60000',
    contextTokens: '32000',
    isDefault: false,
  }
}

function formFromProvider(provider: AiProvider): FormState {
  return {
    id: provider.id,
    name: provider.name,
    kind: provider.kind,
    baseUrl: provider.baseUrl,
    model: provider.model,
    timeoutMs: String(provider.timeoutMs),
    contextTokens: String(provider.contextTokens),
    isDefault: provider.isDefault,
  }
}

function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected AI error.'
}

function keyLabel(provider: AiProvider): string {
  if (provider.keyPersisted) return 'Stored in the OS keychain'
  if (provider.hasKey) return 'Session-only (no keychain available)'
  return 'No key configured'
}

function AnswerText({
  answer,
  sources,
  unmatched,
  onOpenSource,
}: {
  answer: string
  sources: AiSource[]
  unmatched: string[]
  onOpenSource: (path: string, line: number) => void
}) {
  const parts = answer.split(/(\[S\d+\])/g)
  return (
    <div className="ai-answer-text" data-testid="ai-answer">
      {parts.map((part, index) => {
        const match = /^\[(S\d+)\]$/.exec(part)
        if (!match) return <span key={index}>{part}</span>
        const id = match[1]
        const source = sources.find((item) => item.id === id)
        const flagged = unmatched.includes(id) || !source
        if (flagged || !source?.path) {
          return (
            <span key={index} className="ai-citation is-unmatched" title="Citation does not match a supplied source">
              [{id}]
            </span>
          )
        }
        return (
          <button
            key={index}
            type="button"
            className="ai-citation"
            title={`${source.kind}: ${source.label}`}
            onClick={() => onOpenSource(source.path!, source.startLine ?? 1)}
          >
            [{id}]
          </button>
        )
      })}
    </div>
  )
}

export function AiSheet({
  open,
  onOpenChange,
  target,
  valuesMode,
  onOpenSource,
  onProvidersChanged,
  side = false,
}: AiSheetProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [providers, setProviders] = useState<AiProvider[]>([])
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [showSettings, setShowSettings] = useState(false)

  const [form, setForm] = useState<FormState>(emptyForm)
  const [formError, setFormError] = useState<string | null>(null)
  const [keyInput, setKeyInput] = useState('')
  const [keyStatus, setKeyStatus] = useState<AiKeyStatus | null>(null)
  useEffect(() => {
    if (!showSettings) setKeyInput('')
  }, [showSettings])
  const streamToken = useRef(0)

  useEffect(
    () => () => {
      streamToken.current += 1
    },
    [],
  )
  const [testResult, setTestResult] = useState<string | null>(null)
  const [testError, setTestError] = useState<string | null>(null)
  const [testing, setTesting] = useState(false)
  const [models, setModels] = useState<string[]>([])
  const [providerError, setProviderError] = useState<string | null>(null)

  const [preview, setPreview] = useState<Awaited<ReturnType<typeof aiPreview>> | null>(null)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const [includeValues, setIncludeValues] = useState(false)
  const [consent, setConsent] = useState(false)
  const [question, setQuestion] = useState('')
  const [answer, setAnswer] = useState('')
  const [citations, setCitations] = useState<string[]>([])
  const [unmatched, setUnmatched] = useState<string[]>([])
  const [streaming, setStreaming] = useState(false)
  const [answerError, setAnswerError] = useState<string | null>(null)
  const [lastQuestion, setLastQuestion] = useState<string | null>(null)
  const [turns, setTurns] = useState<Array<{ role: 'user' | 'assistant'; content: string }>>([])
  const [history, setHistory] = useState<Awaited<ReturnType<typeof getAiHistory>>>([])

  const selectedProvider = useMemo(
    () => providers.find((provider) => provider.id === selectedId) ?? providers[0] ?? null,
    [providers, selectedId],
  )
  const remote = preview?.remote ?? selectedProvider?.local === false
  const needsConsent = remote && !consent

  useEffect(() => {
    if (!open) return
    let cancelled = false
    void Promise.all([getAiProviders(), getAiHistory()])
      .then(([nextProviders, nextHistory]) => {
        if (cancelled) return
        setProviders(nextProviders)
        setHistory(nextHistory)
        setSelectedId((current) =>
          nextProviders.some((provider) => provider.id === current)
            ? current
            : (nextProviders.find((provider) => provider.isDefault) ?? nextProviders[0])?.id ?? null,
        )
        setShowSettings(nextProviders.length === 0)
        setProviderError(null)
      })
      .catch((error) => {
        if (!cancelled) setProviderError(errorText(error))
      })
    return () => {
      cancelled = true
    }
  }, [open])

  const selectedProviderId = selectedProvider?.id ?? null

  useEffect(() => {
    if (!open || !target || !selectedProviderId || showSettings) return
    let cancelled = false
    void aiPreview(
      { target, includeValues: includeValues && valuesMode },
      selectedProviderId,
    )
      .then((next) => {
        if (!cancelled) {
          setPreview(next)
          setPreviewError(null)
        }
      })
      .catch((error) => {
        if (!cancelled) setPreviewError(errorText(error))
      })
    return () => {
      cancelled = true
    }
  }, [
    open,
    target,
    selectedProviderId,
    selectedProvider?.model,
    selectedProvider?.baseUrl,
    selectedProvider?.contextTokens,
    includeValues,
    valuesMode,
    showSettings,
  ])

  async function reloadProviders(preferred?: string) {
    try {
      const next = await getAiProviders()
      setProviders(next)
      setSelectedId((current) => preferred ?? current ?? next[0]?.id ?? null)
      onProvidersChanged()
      setProviderError(null)
    } catch (error) {
      setProviderError(errorText(error))
    }
  }

  function beginEdit(provider: AiProvider) {
    setForm(formFromProvider(provider))
    setFormError(null)
    setTestResult(null)
    setTestError(null)
    setModels([])
    setShowSettings(true)
    setProviderError(null)
  }

  function beginNew() {
    setForm(emptyForm())
    setFormError(null)
    setTestResult(null)
    setTestError(null)
    setModels([])
    setShowSettings(true)
    setProviderError(null)
  }

  async function saveProvider() {
    const timeoutMs = Number(form.timeoutMs)
    const contextTokens = Number(form.contextTokens)
    if (!Number.isFinite(timeoutMs) || timeoutMs <= 0) {
      setFormError('Timeout must be a positive number of milliseconds.')
      return
    }
    if (!Number.isFinite(contextTokens) || contextTokens < 512) {
      setFormError('Context tokens must be at least 512.')
      return
    }
    const input: AiProviderInput = {
      id: form.id,
      name: form.name,
      kind: form.kind,
      baseUrl: form.baseUrl,
      model: form.model,
      timeoutMs: Math.floor(timeoutMs),
      contextTokens: Math.floor(contextTokens),
      isDefault: form.isDefault,
    }
    try {
      const saved = await saveAiProvider(input)
      setForm(formFromProvider(saved))
      await reloadProviders(saved.id)
      setKeyStatus(null)
      setFormError(null)
    } catch (error) {
      setFormError(errorText(error))
    }
  }

  async function removeProvider(provider: AiProvider) {
    try {
      await deleteAiProvider(provider.id)
      if (form.id === provider.id) setForm(emptyForm())
      await reloadProviders()
    } catch (error) {
      setProviderError(errorText(error))
    }
  }

  async function makeDefault(provider: AiProvider) {
    try {
      await setDefaultAiProvider(provider.id)
      await reloadProviders(provider.id)
    } catch (error) {
      setProviderError(errorText(error))
    }
  }

  async function saveKey() {
    if (!form.id) {
      setFormError('Save the provider first, then add its key.')
      return
    }
    try {
      const status = await setAiKey(form.id, keyInput)
      setKeyStatus(status)
      await reloadProviders(form.id)
    } catch (error) {
      setFormError(errorText(error))
    } finally {
      setKeyInput('')
    }
  }

  async function removeKey() {
    if (!form.id) return
    try {
      const status = await clearAiKey(form.id)
      setKeyStatus(status)
      await reloadProviders(form.id)
    } catch (error) {
      setFormError(errorText(error))
    }
  }

  async function testConnection() {
    if (!form.id) {
      setTestError('Save the provider before testing.')
      return
    }
    setTesting(true)
    setTestError(null)
    setTestResult(null)
    try {
      const result = await testAiProvider(form.id)
      setTestResult(result)
    } catch (error) {
      setTestError(errorText(error))
    } finally {
      setTesting(false)
    }
  }

  async function fetchModels() {
    if (!form.id) {
      setTestError('Save the provider before fetching models.')
      return
    }
    try {
      const list = await listAiModels(form.id)
      setModels(list)
      if (list.length > 0 && !form.model) {
        setForm((current) => ({ ...current, model: list[0] }))
      }
      setTestError(null)
    } catch (error) {
      setTestError(errorText(error))
    }
  }

  async function sendQuestion(retry?: string) {
    const asked = (retry ?? question).trim()
    if (!target || !selectedProvider || !asked || streaming || needsConsent) return
    const token = ++streamToken.current
    setStreaming(true)
    setAnswer('')
    setAnswerError(null)
    setCitations([])
    setUnmatched([])
    setLastQuestion(asked)
    const historyForRequest = turns
    setTurns((current) => [...current, { role: 'user', content: asked }])
    setQuestion('')
    let completed = false
    try {
      await explainWithAi(
        {
          target,
          question: asked,
          profileId: selectedProvider.id,
          includeValues: includeValues && valuesMode,
          consentRemote: consent,
          history: historyForRequest,
        },
        (event) => {
          if (token !== streamToken.current) return
          if (event.type === 'delta') {
            setAnswer((current) => current + event.text)
          } else if (event.type === 'done') {
            completed = true
            setAnswer(event.answer)
            setCitations(event.citations)
            setUnmatched(event.unmatched)
            setTurns((current) => [
              ...current,
              { role: 'assistant', content: event.answer },
            ])
            void getAiHistory().then(setHistory).catch(() => undefined)
          } else if (event.type === 'error') {
            completed = true
            setAnswerError(event.message)
            setTurns((current) =>
              current.length > 0 &&
              current[current.length - 1].role === 'user' &&
              current[current.length - 1].content === asked
                ? current.slice(0, -1)
                : current,
            )
          }
        },
      )
      if (!completed && token === streamToken.current) {
        setAnswerError('The AI request ended without an answer.')
      }
    } catch (error) {
      if (token === streamToken.current) {
        setAnswerError(errorText(error))
        setTurns((current) =>
          current.length > 0 &&
          current[current.length - 1].role === 'user' &&
          current[current.length - 1].content === asked
            ? current.slice(0, -1)
            : current,
        )
      }
    } finally {
      if (token === streamToken.current) setStreaming(false)
    }
  }

  async function stopStreaming() {
    streamToken.current += 1
    setStreaming(false)
    setAnswerError('The AI request was cancelled.')
    try {
      await cancelAi()
    } catch (error) {
      setAnswerError(errorText(error))
    }
  }

  async function removeHistory(id: string) {
    try {
      await deleteAiAnswer(id)
      setHistory((current) => current.filter((item) => item.id !== id))
    } catch (error) {
      setAnswerError(errorText(error))
    }
  }

  async function clearHistory() {
    try {
      await clearAiHistory()
      setHistory([])
    } catch (error) {
      setAnswerError(errorText(error))
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange} modal={!side}>
      <Dialog.Portal>
        {side ? null : <Dialog.Backdrop className="ai-backdrop" />}
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className={`ai-sheet${side ? ' is-side' : ''}`}
        >
          <header className="ai-sheet-head">
            <div>
              <Dialog.Title className="ai-sheet-title">
                <Sparkles size={16} aria-hidden="true" /> AI explanation
              </Dialog.Title>
              <Dialog.Description className="ai-sheet-description">
                AI-generated explanations over observed evidence. The evidence panels stay
                authoritative and are never replaced by this text.
              </Dialog.Description>
            </div>
            <div className="ai-sheet-head-actions">
              <button
                type="button"
                className="ai-icon-button"
                onClick={() => setShowSettings((current) => !current)}
                aria-pressed={showSettings}
                title="AI provider settings"
              >
                <Settings2 size={15} aria-hidden="true" /> Settings
              </button>
              <Dialog.Close className="ai-icon-button" aria-label="Close AI explanation">
                <X size={16} aria-hidden="true" />
              </Dialog.Close>
            </div>
          </header>

          {showSettings ? (
            <section className="ai-settings" aria-label="AI provider settings">
              <div className="ai-settings-layout">
                <aside className="ai-provider-list">
                  <div className="ai-section-head">
                    <h3>Providers</h3>
                    <button type="button" className="ai-small-button" onClick={beginNew}>
                      New provider
                    </button>
                  </div>
                  {providers.length === 0 ? (
                    <p className="ai-muted">
                      No provider is configured. Add a local OpenAI-compatible endpoint or a
                      remote provider. No AI request runs until you ask for one.
                    </p>
                  ) : (
                    <ul>
                      {providers.map((provider) => (
                        <li key={provider.id}>
                          <button
                            type="button"
                            className={`ai-provider-row${provider.id === selectedId ? ' is-active' : ''}`}
                            onClick={() => {
                              setSelectedId(provider.id)
                              beginEdit(provider)
                            }}
                          >
                            <span className="ai-provider-name">{provider.name}</span>
                            <span className="ai-provider-meta">
                              {provider.local ? <Monitor size={12} /> : <Globe2 size={12} />}
                              {provider.local ? 'Local' : 'Remote'} · {provider.model}
                              {provider.isDefault ? ' · Default' : ''}
                            </span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                  {providerError ? (
                    <p className="ai-error" role="alert">
                      {providerError}
                    </p>
                  ) : null}
                </aside>

                <div className="ai-provider-editor">
                  <div className="ai-section-head">
                    <h3>{form.id ? 'Edit provider' : 'New provider'}</h3>
                    <div className="ai-row">
                      {form.id ? (
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => {
                            const current = providers.find((item) => item.id === form.id)
                            if (current) void makeDefault(current)
                          }}
                          disabled={providers.find((item) => item.id === form.id)?.isDefault}
                        >
                          Make default
                        </button>
                      ) : null}
                      {form.id ? (
                        <button
                          type="button"
                          className="ai-small-button is-danger"
                          onClick={() => {
                            const current = providers.find((item) => item.id === form.id)
                            if (current) void removeProvider(current)
                          }}
                        >
                          <Trash2 size={13} aria-hidden="true" /> Delete
                        </button>
                      ) : null}
                    </div>
                  </div>
                  <label className="ai-field">
                    <span>Name</span>
                    <input
                      value={form.name}
                      onChange={(event) => setForm({ ...form, name: event.target.value })}
                      placeholder="Local model"
                    />
                  </label>
                  <label className="ai-field">
                    <span>Provider type</span>
                    <select
                      value={form.kind}
                      onChange={(event) => {
                        const kind = event.target.value as AiProviderKind
                        setForm({
                          ...form,
                          kind,
                          baseUrl:
                            form.baseUrl === kindDefaultUrl[form.kind]
                              ? kindDefaultUrl[kind]
                              : form.baseUrl,
                        })
                      }}
                    >
                      {(Object.keys(kindLabel) as AiProviderKind[]).map((kind) => (
                        <option key={kind} value={kind}>
                          {kindLabel[kind]}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="ai-field">
                    <span>Base URL</span>
                    <input
                      value={form.baseUrl}
                      onChange={(event) => setForm({ ...form, baseUrl: event.target.value })}
                      placeholder="http://127.0.0.1:11434/v1"
                    />
                  </label>
                  <div className="ai-field-grid">
                    <label className="ai-field">
                      <span>Model</span>
                      <input
                        value={form.model}
                        list="ai-model-options"
                        onChange={(event) => setForm({ ...form, model: event.target.value })}
                        placeholder="Model id"
                      />
                      <datalist id="ai-model-options">
                        {models.map((model) => (
                          <option key={model} value={model} />
                        ))}
                      </datalist>
                    </label>
                    <label className="ai-field">
                      <span>Timeout (ms)</span>
                      <input
                        type="number"
                        min={1}
                        max={600000}
                        value={form.timeoutMs}
                        onChange={(event) => setForm({ ...form, timeoutMs: event.target.value })}
                      />
                    </label>
                  </div>
                  <div className="ai-field-grid">
                    <label className="ai-field">
                      <span>Context tokens</span>
                      <input
                        type="number"
                        min={512}
                        max={2000000}
                        value={form.contextTokens}
                        onChange={(event) =>
                          setForm({ ...form, contextTokens: event.target.value })
                        }
                      />
                    </label>
                    <label className="ai-check">
                      <input
                        type="checkbox"
                        checked={form.isDefault}
                        onChange={(event) => setForm({ ...form, isDefault: event.target.checked })}
                      />
                      <span>Use as default</span>
                    </label>
                  </div>
                  <p className="ai-provider-kind-note">
                    {form.kind === 'open_ai_compatible'
                      ? 'OpenAI-compatible endpoints include Ollama, LM Studio, llama.cpp, vLLM and hosted compatible APIs.'
                      : 'This provider uses its native Messages/GenerateContent protocol.'}
                  </p>
                  <div className="ai-row">
                    <button type="button" className="ai-primary-button" onClick={() => void saveProvider()}>
                      Save provider
                    </button>
                    {form.id ? (
                      <>
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => void fetchModels()}
                        >
                          Fetch models
                        </button>
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => void testConnection()}
                          disabled={testing}
                        >
                          {testing ? <LoaderCircle className="spin" size={13} /> : <RefreshCw size={13} />}
                          Test connection
                        </button>
                      </>
                    ) : null}
                  </div>
                  {testResult ? (
                    <p className="ai-success" role="status">
                      Connection works: {testResult.slice(0, 160)}
                    </p>
                  ) : null}
                  {testError ? (
                    <p className="ai-error" role="alert">
                      {testError}
                    </p>
                  ) : null}
                  {formError ? (
                    <p className="ai-error" role="alert">
                      {formError}
                    </p>
                  ) : null}

                  {form.id ? (
                    <div className="ai-key-box">
                      <div className="ai-section-head">
                        <h3>
                          <KeyRound size={14} aria-hidden="true" /> API key
                        </h3>
                      </div>
                      <p className="ai-muted">
                        {keyStatus
                          ? keyStatus.persisted
                            ? 'Stored in the OS keychain.'
                            : 'Session-only; no keychain is available.'
                          : selectedProvider
                            ? keyLabel(selectedProvider)
                            : 'No key configured'}
                      </p>
                      <div className="ai-row">
                        <input
                          type="password"
                          autoComplete="off"
                          value={keyInput}
                          onChange={(event) => setKeyInput(event.target.value)}
                          placeholder="Enter a key (never stored in the database)"
                          aria-label="API key"
                        />
                        <button type="button" className="ai-small-button" onClick={() => void saveKey()}>
                          Save key
                        </button>
                        <button type="button" className="ai-small-button" onClick={() => void removeKey()}>
                          Clear key
                        </button>
                      </div>
                    </div>
                  ) : null}
                </div>
              </div>
            </section>
          ) : (
            <section className="ai-explain" aria-label="AI explanation">
              {providers.length === 0 ? (
                <div className="ai-empty">
                  <p>No AI provider is configured. Add a local or remote provider in Settings.</p>
                  <button
                    type="button"
                    className="ai-primary-button"
                    onClick={() => setShowSettings(true)}
                  >
                    Open AI settings
                  </button>
                </div>
              ) : (
                <>
                  <div className="ai-target-bar">
                    <div>
                      <div className="ai-target-label">
                        {preview?.targetLabel ??
                          (target
                            ? 'Preparing the evidence preview…'
                            : 'Select a step or action and choose Explain')}
                      </div>
                      <div className="ai-target-meta">
                        {selectedProvider ? (
                          <>
                            {selectedProvider.local ? <Monitor size={12} /> : <Globe2 size={12} />}
                            {selectedProvider.local ? 'Local provider' : 'Remote provider'} ·{' '}
                            {selectedProvider.name} · {selectedProvider.model}
                          </>
                        ) : null}
                      </div>
                    </div>
                    <label className="ai-field ai-field-inline">
                      <span>Provider</span>
                      <select
                        value={selectedProvider?.id ?? ''}
                        onChange={(event) => {
                          setSelectedId(event.target.value)
                          setConsent(false)
                          setPreview(null)
                          setPreviewError(null)
                          setAnswer('')
                          setAnswerError(null)
                          setCitations([])
                          setUnmatched([])
                          setTurns([])
                        }}
                      >
                        {providers.map((provider) => (
                          <option key={provider.id} value={provider.id}>
                            {provider.name} ({provider.local ? 'local' : 'remote'})
                          </option>
                        ))}
                      </select>
                    </label>
                  </div>

                  {previewError ? (
                    <p className="ai-error" role="alert">
                      {previewError}
                    </p>
                  ) : null}
                  {preview ? (
                    <details className="ai-preview" open={remote}>
                      <summary>
                        Context preview · {preview.estimatedTokens} / {preview.budgetTokens} tokens ·{' '}
                        {preview.sources.length} sources
                      </summary>
                      {remote ? (
                        <div className="ai-consent">
                          <p>
                            <Globe2 size={14} aria-hidden="true" /> This provider is remote. The
                            preview below is the exact brief Elucid will send. Remote use needs
                            explicit consent for this send.
                          </p>
                          <label className="ai-check">
                            <input
                              type="checkbox"
                              checked={consent}
                              onChange={(event) => setConsent(event.target.checked)}
                            />
                            <span>I consent to sending this preview to {selectedProvider?.name}</span>
                          </label>
                        </div>
                      ) : null}
                      <div className="ai-preview-meta">
                        {preview.valuesIncluded
                          ? 'Redacted values included (values mode is on).'
                          : 'Values are not included in this brief.'}
                      </div>
                      <pre className="ai-preview-context">{preview.context}</pre>
                      <div className="ai-sources">
                        <h4>Sources in this brief</h4>
                        <ul>
                          {preview.sources.map((source) => (
                            <li key={source.id}>
                              <span className="ai-source-id">[{source.id}]</span>
                              {source.path ? (
                                <button
                                  type="button"
                                  className="ai-source-button"
                                  onClick={() => onOpenSource(source.path!, source.startLine ?? 1)}
                                >
                                  {source.label}
                                </button>
                              ) : (
                                <span>{source.label}</span>
                              )}
                              <span className="ai-source-kind">{source.kind}</span>
                            </li>
                          ))}
                        </ul>
                      </div>
                    </details>
                  ) : target ? (
                    <p className="ai-muted">
                      <LoaderCircle className="spin" size={13} /> Preparing the preview…
                    </p>
                  ) : null}

                  {valuesMode ? (
                    <label className="ai-check">
                      <input
                        type="checkbox"
                        checked={includeValues}
                        onChange={(event) => setIncludeValues(event.target.checked)}
                      />
                      <span>Include redacted captured values in the brief</span>
                    </label>
                  ) : null}

                  {target ? (
                    <div className="ai-ask">
                      <label className="ai-field">
                        <span>Question</span>
                        <textarea
                          value={question}
                          onChange={(event) => setQuestion(event.target.value)}
                          rows={3}
                          placeholder="Explain what happened and how it connects to the code."
                        />
                      </label>
                      <div className="ai-row">
                        <button
                          type="button"
                          className="ai-primary-button"
                          onClick={() => void sendQuestion()}
                          disabled={
                            streaming || !question.trim() || needsConsent || !selectedProvider
                          }
                        >
                          {streaming ? <LoaderCircle className="spin" size={13} /> : <Sparkles size={13} />}
                          Explain
                        </button>
                        {streaming ? (
                          <button
                            type="button"
                            className="ai-small-button"
                            onClick={() => void stopStreaming()}
                          >
                            <Square size={12} /> Stop
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => setTurns([])}
                          disabled={streaming || turns.length === 0}
                        >
                          New topic
                        </button>
                      </div>
                      {needsConsent ? (
                        <p className="ai-warning" role="status">
                          Review the preview and consent above before sending to a remote provider.
                        </p>
                      ) : null}
                    </div>
                  ) : null}

                  {answer || answerError ? (
                    <article className="ai-answer" aria-label="AI answer">
                      <header className="ai-answer-head">
                        <span className="ai-generated-badge">AI-generated</span>
                        <span className="ai-muted">
                          {selectedProvider?.name} · {selectedProvider?.model}
                        </span>
                        {streaming ? (
                          <span className="ai-muted">
                            <LoaderCircle className="spin" size={12} /> streaming…
                          </span>
                        ) : null}
                      </header>
                      {answer ? (
                        <AnswerText
                          answer={answer}
                          sources={preview?.sources ?? []}
                          unmatched={unmatched}
                          onOpenSource={onOpenSource}
                        />
                      ) : null}
                      {answerError ? (
                        <div className="ai-error-row">
                          <p className="ai-error" role="alert">
                            <CircleAlert size={14} aria-hidden="true" /> {answerError}
                          </p>
                          {lastQuestion ? (
                            <button
                              type="button"
                              className="ai-small-button"
                              onClick={() => void sendQuestion(lastQuestion)}
                              disabled={streaming || needsConsent}
                            >
                              <RefreshCw size={12} /> Retry
                            </button>
                          ) : null}
                        </div>
                      ) : null}
                      {unmatched.length > 0 ? (
                        <p className="ai-warning" role="status">
                          Citations not in the supplied sources: {unmatched.join(', ')}
                        </p>
                      ) : null}
                      {citations.length > 0 ? (
                        <p className="ai-muted">Cited: {citations.join(', ')}</p>
                      ) : null}
                      {preview ? (
                        <div className="ai-sources">
                          <h4>Sources used</h4>
                          <ul>
                            {preview.sources.slice(0, 12).map((source) => (
                              <li key={source.id}>
                                <span className="ai-source-id">[{source.id}]</span>
                                {source.path ? (
                                  <button
                                    type="button"
                                    className="ai-source-button"
                                    onClick={() => onOpenSource(source.path!, source.startLine ?? 1)}
                                  >
                                    {source.label}
                                  </button>
                                ) : (
                                  <span>{source.label}</span>
                                )}
                              </li>
                            ))}
                          </ul>
                        </div>
                      ) : null}
                    </article>
                  ) : null}

                  <div className="ai-history">
                    <div className="ai-section-head">
                      <h3>Local AI history</h3>
                      <button
                        type="button"
                        className="ai-small-button"
                        onClick={() => void clearHistory()}
                        disabled={history.length === 0}
                      >
                        Clear history
                      </button>
                    </div>
                    {history.length === 0 ? (
                      <p className="ai-muted">No AI answers are stored locally yet.</p>
                    ) : (
                      <ul>
                        {history.slice(0, 8).map((item) => (
                          <li key={item.id}>
                            <div className="ai-history-row">
                              <span className="ai-history-question">{item.question}</span>
                              <span className="ai-muted">
                                {item.providerName} · {item.model}
                              </span>
                              <button
                                type="button"
                                className="ai-icon-button"
                                onClick={() => void removeHistory(item.id)}
                                aria-label={`Delete AI answer: ${item.question}`}
                              >
                                <Trash2 size={13} aria-hidden="true" />
                              </button>
                            </div>
                            <p className="ai-history-answer">{item.answer.slice(0, 240)}</p>
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>
                </>
              )}
            </section>
          )}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
