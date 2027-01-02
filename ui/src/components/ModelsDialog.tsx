import { Dialog } from '@base-ui/react/dialog'
import {
  Boxes,
  CircleAlert,
  CircleCheck,
  Download,
  ExternalLink,
  LoaderCircle,
  RefreshCw,
  Search,
  Trash2,
  X,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { useDialogFocusReturn } from '../focusReturn'
import { Button } from './ui/button'
import { LocalModelsCard } from './LocalModelsCard'
import { OmniVoiceModelCard } from './OmniVoiceModelCard'
import { TinyAsrModelCard } from './TinyAsrModelCard'
import { FastVoiceCard } from './FastVoiceCard'
import {
  applyFastVoice,
  applyOmniForVoice,
  applyTinyAsrForVoice,
  clearAiKey,
  deleteAiProvider,
  getAiProviders,
  getFastVoiceStatus,
  getOmniModelStatus,
  getOmniRuntimeStatus,
  getSearchStatus,
  getTinyAsrStatus,
  openExternal,
  prepareFastVoice,
  prepareOmniModel,
  prepareSearchModel,
  prepareTinyAsrModel,
  saveAiProvider,
  setAiKey,
  setDefaultAiProvider,
  startOmniRuntime,
  testAiProvider,
} from '../api'
import type {
  AiKeyStatus,
  AiProvider,
  AiProviderInput,
  AiProviderKind,
  SearchStatus,
  VoiceStatus,
} from '../types'

const SEARCH_MODEL_URL = 'https://huggingface.co/google/embeddinggemma-2'

const KIND_LABELS: Record<AiProviderKind, string> = {
  open_ai_compatible: 'OpenAI-compatible / local',
  anthropic: 'Anthropic Messages',
  gemini: 'Google Gemini',
}

const KIND_DEFAULT_URL: Record<AiProviderKind, string> = {
  open_ai_compatible: 'http://127.0.0.1:11434/v1',
  anthropic: 'https://api.anthropic.com',
  gemini: 'https://generativelanguage.googleapis.com',
}

type Preset = {
  id: string
  label: string
  name: string
  kind: AiProviderKind
  baseUrl: string
  model: string
  contextTokens: number
  timeoutMs: number
}

const PRESETS: Preset[] = [
  {
    id: 'anthropic',
    label: 'Anthropic (Claude)',
    name: 'Anthropic',
    kind: 'anthropic',
    baseUrl: 'https://api.anthropic.com',
    model: 'claude-sonnet-4-5',
    contextTokens: 200_000,
    timeoutMs: 120_000,
  },
  {
    id: 'openai',
    label: 'OpenAI',
    name: 'OpenAI',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.openai.com/v1',
    model: 'gpt-4.1-mini',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'gemini',
    label: 'Google Gemini',
    name: 'Google Gemini',
    kind: 'gemini',
    baseUrl: KIND_DEFAULT_URL.gemini,
    model: 'gemini-2.5-flash',
    contextTokens: 1_000_000,
    timeoutMs: 120_000,
  },
  {
    id: 'deepseek',
    label: 'DeepSeek',
    name: 'DeepSeek',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.deepseek.com/v1',
    model: 'deepseek-chat',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'kimi',
    label: 'Moonshot Kimi',
    name: 'Moonshot Kimi',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.moonshot.ai/v1',
    model: 'kimi-latest',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'minimax',
    label: 'MiniMax',
    name: 'MiniMax',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.minimax.io/v1',
    model: 'MiniMax-M2',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'qwen',
    label: 'Alibaba Qwen (DashScope)',
    name: 'Alibaba Qwen',
    kind: 'open_ai_compatible',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    model: 'qwen-plus',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'zhipu',
    label: 'Zhipu GLM (Z.ai)',
    name: 'Zhipu GLM',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.z.ai/api/paas/v4',
    model: 'glm-4.6',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'doubao',
    label: 'ByteDance Doubao (Ark)',
    name: 'ByteDance Doubao',
    kind: 'open_ai_compatible',
    baseUrl: 'https://ark.cn-beijing.volces.com/api/v3',
    model: 'doubao-seed-1-6',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'ernie',
    label: 'Baidu ERNIE (Qianfan)',
    name: 'Baidu ERNIE',
    kind: 'open_ai_compatible',
    baseUrl: 'https://qianfan.baidubce.com/v2',
    model: 'ernie-4.5-turbo-128k',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'yi',
    label: '01.AI Yi',
    name: '01.AI',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.lingyiwanwu.com/v1',
    model: 'yi-lightning',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'siliconflow',
    label: 'SiliconFlow',
    name: 'SiliconFlow',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.siliconflow.cn/v1',
    model: 'deepseek-ai/DeepSeek-V3',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'hunyuan',
    label: 'Tencent Hunyuan',
    name: 'Tencent Hunyuan',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.hunyuan.cloud.tencent.com/v1',
    model: 'hunyuan-turbos-latest',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'spark',
    label: 'iFlytek Spark',
    name: 'iFlytek Spark',
    kind: 'open_ai_compatible',
    baseUrl: 'https://spark-api-open.xf-yun.com/v1',
    model: 'generalv3.5',
    contextTokens: 32_000,
    timeoutMs: 120_000,
  },
  {
    id: 'xai',
    label: 'xAI (Grok)',
    name: 'xAI',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.x.ai/v1',
    model: 'grok-4',
    contextTokens: 256_000,
    timeoutMs: 120_000,
  },
  {
    id: 'mistral',
    label: 'Mistral',
    name: 'Mistral',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.mistral.ai/v1',
    model: 'mistral-large-latest',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'groq',
    label: 'Groq',
    name: 'Groq',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.groq.com/openai/v1',
    model: 'llama-3.3-70b-versatile',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'together',
    label: 'Together AI',
    name: 'Together AI',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.together.xyz/v1',
    model: '',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'perplexity',
    label: 'Perplexity',
    name: 'Perplexity',
    kind: 'open_ai_compatible',
    baseUrl: 'https://api.perplexity.ai',
    model: 'sonar-pro',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'openrouter',
    label: 'OpenRouter',
    name: 'OpenRouter',
    kind: 'open_ai_compatible',
    baseUrl: 'https://openrouter.ai/api/v1',
    model: '',
    contextTokens: 128_000,
    timeoutMs: 120_000,
  },
  {
    id: 'ollama',
    label: 'Ollama (local)',
    name: 'Ollama',
    kind: 'open_ai_compatible',
    baseUrl: 'http://127.0.0.1:11434/v1',
    model: '',
    contextTokens: 32_768,
    timeoutMs: 120_000,
  },
  {
    id: 'lmstudio',
    label: 'LM Studio (local)',
    name: 'LM Studio',
    kind: 'open_ai_compatible',
    baseUrl: 'http://127.0.0.1:1234/v1',
    model: '',
    contextTokens: 32_768,
    timeoutMs: 120_000,
  },
  {
    id: 'llamacpp',
    label: 'llama.cpp / Strata (local)',
    name: 'Local llama.cpp',
    kind: 'open_ai_compatible',
    baseUrl: 'http://127.0.0.1:8086/v1',
    model: '',
    contextTokens: 32_768,
    timeoutMs: 600_000,
  },
  {
    id: 'custom',
    label: 'Custom OpenAI-compatible',
    name: 'Custom provider',
    kind: 'open_ai_compatible',
    baseUrl: '',
    model: '',
    contextTokens: 32_768,
    timeoutMs: 120_000,
  },
]

type ProviderForm = {
  id: string | null
  name: string
  kind: AiProviderKind
  baseUrl: string
  model: string
  timeoutMs: string
  contextTokens: string
  isDefault: boolean
}

function formFromPreset(preset: Preset): ProviderForm {
  return {
    id: null,
    name: preset.name,
    kind: preset.kind,
    baseUrl: preset.baseUrl,
    model: preset.model,
    timeoutMs: String(preset.timeoutMs),
    contextTokens: String(preset.contextTokens),
    isDefault: false,
  }
}

function formFromProvider(provider: AiProvider): ProviderForm {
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

function emptyForm(): ProviderForm {
  return {
    id: null,
    name: '',
    kind: 'open_ai_compatible',
    baseUrl: KIND_DEFAULT_URL.open_ai_compatible,
    model: '',
    timeoutMs: '120000',
    contextTokens: '32000',
    isDefault: false,
  }
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let value = bytes
  let index = 0
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024
    index += 1
  }
  return `${value >= 10 || index === 0 ? Math.round(value) : value.toFixed(1)} ${units[index]}`
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected error.'
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms))
}

export type ModelsDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  onStartVoice?: () => void
  onOpenVoiceSetup?: () => void
}

export function ModelsDialog({
  open,
  onOpenChange,
  onStartVoice,
  onOpenVoiceSetup,
}: ModelsDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [providers, setProviders] = useState<AiProvider[]>([])
  const [providerError, setProviderError] = useState<string | null>(null)
  const [form, setForm] = useState<ProviderForm | null>(null)
  const [formError, setFormError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [testing, setTesting] = useState(false)
  const [testResult, setTestResult] = useState<string | null>(null)
  const [testError, setTestError] = useState<string | null>(null)
  const [keyInput, setKeyInput] = useState('')
  const [keyStatus, setKeyStatus] = useState<AiKeyStatus | null>(null)
  const [keyError, setKeyError] = useState<string | null>(null)
  const [search, setSearch] = useState<SearchStatus | null>(null)
  const [searchError, setSearchError] = useState<string | null>(null)
  const [searchBusy, setSearchBusy] = useState(false)
  const [setupBusy, setSetupBusy] = useState(false)
  const [setupStep, setSetupStep] = useState<string | null>(null)
  const [setupError, setSetupError] = useState<string | null>(null)
  const [setupDone, setSetupDone] = useState(false)
  const [notice, setNotice] = useState<string | null>(null)

  const loadProviders = useCallback(async () => {
    try {
      setProviders(await getAiProviders())
      setProviderError(null)
    } catch (reason) {
      setProviderError(errorMessage(reason))
    }
  }, [])

  const loadSearch = useCallback(async () => {
    try {
      setSearch(await getSearchStatus())
      setSearchError(null)
    } catch (reason) {
      setSearchError(errorMessage(reason))
    }
  }, [])

  useEffect(() => {
    if (!open) return
    setNotice(null)
    void loadProviders()
    void loadSearch()
  }, [open, loadProviders, loadSearch])

  const searchActive =
    search?.model.state === 'downloading' || search?.model.state === 'verifying'
  useEffect(() => {
    if (!open || !searchActive) return
    const timer = window.setInterval(() => {
      void loadSearch()
    }, 1500)
    return () => window.clearInterval(timer)
  }, [open, searchActive, loadSearch])

  const editingProviderId = form?.id ?? null
  useEffect(() => {
    if (!editingProviderId) return
    setKeyInput('')
    setKeyStatus(null)
    setKeyError(null)
    setTestResult(null)
    setTestError(null)
  }, [editingProviderId])

  const beginNew = (preset?: Preset) => {
    setForm(preset ? formFromPreset(preset) : emptyForm())
    setFormError(null)
    setTestResult(null)
    setTestError(null)
    setNotice(null)
  }

  const beginEdit = (provider: AiProvider) => {
    setForm(formFromProvider(provider))
    setFormError(null)
    setTestResult(null)
    setTestError(null)
    setNotice(null)
  }

  const saveProvider = async () => {
    if (!form) return
    const timeoutMs = Number(form.timeoutMs)
    const contextTokens = Number(form.contextTokens)
    if (!form.name.trim()) {
      setFormError('Give the provider a name.')
      return
    }
    if (!form.baseUrl.trim()) {
      setFormError('Enter the provider base URL.')
      return
    }
    if (!form.model.trim()) {
      setFormError('Enter a model id (or fetch the models after saving).')
      return
    }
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
      name: form.name.trim(),
      kind: form.kind,
      baseUrl: form.baseUrl.trim(),
      model: form.model.trim(),
      timeoutMs: Math.floor(timeoutMs),
      contextTokens: Math.floor(contextTokens),
      isDefault: form.isDefault,
    }
    setSaving(true)
    setFormError(null)
    try {
      const saved = await saveAiProvider(input)
      setForm(formFromProvider(saved))
      setNotice(`${saved.name} is saved${saved.isDefault ? ' and used by default' : ''}.`)
      await loadProviders()
    } catch (reason) {
      setFormError(errorMessage(reason))
    } finally {
      setSaving(false)
    }
  }

  const makeDefault = async (provider: AiProvider) => {
    setProviderError(null)
    try {
      await setDefaultAiProvider(provider.id)
      await loadProviders()
      setNotice(`${provider.name} is now the default AI model.`)
    } catch (reason) {
      setProviderError(errorMessage(reason))
    }
  }

  const removeProvider = async (provider: AiProvider) => {
    setProviderError(null)
    try {
      await deleteAiProvider(provider.id)
      if (form?.id === provider.id) setForm(null)
      await loadProviders()
    } catch (reason) {
      setProviderError(errorMessage(reason))
    }
  }

  const saveKey = async () => {
    if (!form?.id || !keyInput.trim()) return
    setKeyError(null)
    try {
      const next = await setAiKey(form.id, keyInput.trim())
      setKeyStatus(next)
      setKeyInput('')
      setNotice('API key saved.')
      await loadProviders()
    } catch (reason) {
      setKeyError(errorMessage(reason))
    }
  }

  const removeKey = async () => {
    if (!form?.id) return
    setKeyError(null)
    try {
      const next = await clearAiKey(form.id)
      setKeyStatus(next)
      setNotice('API key cleared.')
      await loadProviders()
    } catch (reason) {
      setKeyError(errorMessage(reason))
    }
  }

  const testConnection = async () => {
    if (!form?.id) return
    setTesting(true)
    setTestResult(null)
    setTestError(null)
    try {
      const result = await testAiProvider(form.id)
      setTestResult(result)
    } catch (reason) {
      setTestError(errorMessage(reason))
    } finally {
      setTesting(false)
    }
  }

  const downloadSearch = async () => {
    setSearchBusy(true)
    setSearchError(null)
    try {
      setSearch(await prepareSearchModel())
    } catch (reason) {
      setSearchError(errorMessage(reason))
      void loadSearch()
    } finally {
      setSearchBusy(false)
    }
  }

  const setUpLocalVoice = async () => {
    setSetupBusy(true)
    setSetupError(null)
    setSetupDone(false)
    try {
      // The small parts first: hearing, talking and plain commands work within
      // a minute, while the large model is still on its way.
      setSetupStep('Checking TinyASR speech-to-text…')
      let tiny = await getTinyAsrStatus()
      if (tiny.state !== 'ready') {
        setSetupStep('Downloading TinyASR speech-to-text…')
        tiny = await prepareTinyAsrModel()
      }
      await applyTinyAsrForVoice()
      const fast = await getFastVoiceStatus()
      if (fast.state !== 'unsupported') {
        if (fast.state !== 'ready') {
          setSetupStep('Downloading the fast voice…')
          await prepareFastVoice()
        }
        await applyFastVoice(true)
      }
      setSetupStep('Checking MiniCPM-o 5.5…')
      let omni = await getOmniModelStatus()
      if (omni.state !== 'ready') {
        setSetupStep('Downloading MiniCPM-o 5.5 (~24 GB)…')
        omni = await prepareOmniModel()
      }
      setSetupStep('Starting the local voice engine…')
      let runtime = await getOmniRuntimeStatus()
      if (!runtime.ready) {
        runtime = await startOmniRuntime()
        let attempts = 0
        while (!runtime.ready && runtime.state !== 'failed' && attempts < 240) {
          await sleep(1500)
          runtime = await getOmniRuntimeStatus()
          attempts += 1
        }
      }
      if (!runtime.ready) {
        throw new Error(runtime.error || 'The local voice engine did not start.')
      }
      setSetupStep('Connecting voice mode to MiniCPM-o 5.5…')
      await applyOmniForVoice()
      setSetupStep('Local voice is ready.')
      setSetupDone(true)
      await loadProviders()
    } catch (reason) {
      setSetupError(errorMessage(reason))
    } finally {
      setSetupBusy(false)
    }
  }

  const selectedProvider = form?.id
    ? (providers.find((provider) => provider.id === form.id) ?? null)
    : null
  const searchModel = search?.model ?? null
  const searchPercent =
    searchModel && searchModel.totalBytes > 0
      ? Math.min(
          100,
          Math.round((searchModel.bytesDownloaded / searchModel.totalBytes) * 100),
        )
      : 0

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="palette-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette models-dialog"
          aria-label="Models and AI setup"
        >
          <div className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Boxes size={16} aria-hidden="true" /> Models &amp; AI
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Download the on-device models or connect any AI model — a paid API (Anthropic,
                OpenAI, Gemini, DeepSeek, Kimi, MiniMax, Qwen, GLM, OpenRouter and more) or a
                local server (Ollama, LM Studio, llama.cpp, Strata) or a downloaded uncensored
                local model. Everything is optional: pick what you need.
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close models and AI">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </div>

          <div className="keymap-scroll models-dialog-scroll">
            <section className="models-section models-setup-panel" aria-label="One-click local voice">
              <div>
                <h3 className="models-section-title">One-click local voice</h3>
                <p className="ai-muted">
                  Download the on-device models, start the local voice engine and use them for
                  voice mode.
                </p>
              </div>
              <div className="ai-row">
                <Button
                  type="button"
                  onClick={() => void setUpLocalVoice()}
                  disabled={setupBusy}
                >
                  {setupBusy ? (
                    <LoaderCircle size={14} aria-hidden="true" className="index-spin" />
                  ) : (
                    <Download size={14} aria-hidden="true" />
                  )}
                  {setupBusy ? 'Setting up…' : 'Set up local voice'}
                </Button>
                {setupDone && onStartVoice ? (
                  <Button type="button" variant="secondary" onClick={onStartVoice}>
                    Start voice mode
                  </Button>
                ) : null}
              </div>
              {setupStep ? (
                <p className={setupDone ? 'ai-success' : 'ai-muted'} role="status">
                  {setupStep}
                </p>
              ) : null}
              {setupError ? (
                <p className="ai-error" role="alert">
                  {setupError}
                </p>
              ) : null}
            </section>

            <section className="models-section" aria-label="On-device models">
              <h3 className="models-section-title">On-device models</h3>

              <div className="omni-model" aria-label="EmbeddingGemma 2 code search model">
                <div className="omni-model-block">
                  <div className="omni-model-block-head">
                    <span className="omni-model-icon" aria-hidden="true">
                      <Search size={15} />
                    </span>
                    <div>
                      <h3 className="omni-model-title">EmbeddingGemma 2</h3>
                      <p className="omni-model-subtitle">
                        Code search · semantic &amp; hybrid project search on this computer
                      </p>
                    </div>
                  </div>
                  {searchModel ? (
                    <>
                      <div className="search-model-state">
                        <span
                          className={`search-model-badge is-${searchModel.state}`}
                          data-state={searchModel.state}
                        >
                          {searchModel.state === 'ready' ? (
                            <CircleCheck size={14} aria-hidden="true" />
                          ) : searchModel.state === 'downloading' ||
                            searchModel.state === 'verifying' ? (
                            <LoaderCircle size={14} aria-hidden="true" className="index-spin" />
                          ) : (
                            <Download size={14} aria-hidden="true" />
                          )}
                          {searchModel.state === 'ready'
                            ? 'Ready'
                            : searchModel.state === 'downloading'
                              ? 'Downloading'
                              : searchModel.state === 'verifying'
                                ? 'Verifying'
                                : searchModel.state === 'failed'
                                  ? 'Failed'
                                  : 'Not downloaded'}
                        </span>
                        <span className="search-model-loaded">
                          {formatBytes(searchModel.totalBytes)}
                        </span>
                      </div>
                      {searchModel.state === 'downloading' ||
                      searchModel.state === 'verifying' ? (
                        <div className="search-model-progress" aria-live="polite">
                          <div
                            className="search-progress"
                            role="progressbar"
                            aria-label="EmbeddingGemma download progress"
                            aria-valuemin={0}
                            aria-valuemax={searchModel.totalBytes}
                            aria-valuenow={Math.min(
                              searchModel.bytesDownloaded,
                              searchModel.totalBytes,
                            )}
                          >
                            <span style={{ width: `${searchPercent}%` }} />
                          </div>
                          <span>
                            {formatBytes(searchModel.bytesDownloaded)} /{' '}
                            {formatBytes(searchModel.totalBytes)} · {searchPercent}%
                          </span>
                        </div>
                      ) : null}
                      {searchModel.state === 'failed' && searchModel.error ? (
                        <p className="search-banner is-error" role="alert">
                          <CircleAlert size={15} aria-hidden="true" />
                          {searchModel.error}
                        </p>
                      ) : null}
                      <div className="omni-model-actions">
                        {searchModel.state === 'missing' ||
                        searchModel.state === 'failed' ? (
                          <Button
                            variant="secondary"
                            size="sm"
                            onClick={() => void downloadSearch()}
                            disabled={searchBusy}
                          >
                            <Download size={14} aria-hidden="true" />
                            {searchBusy ? 'Downloading…' : 'Download model'}
                          </Button>
                        ) : null}
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={() => void openExternal(SEARCH_MODEL_URL)}
                        >
                          <ExternalLink size={14} aria-hidden="true" />
                          Model page
                        </Button>
                      </div>
                      <div className="search-model-attribution">
                        <p className="search-model-id">{searchModel.model.id}</p>
                        <p>
                          {searchModel.model.license} · {searchModel.model.source}
                        </p>
                        <p className="search-model-version" title={searchModel.model.version}>
                          {searchModel.model.version}
                        </p>
                      </div>
                    </>
                  ) : (
                    <p className="search-model-loaded">Checking model status…</p>
                  )}
                  {searchError ? (
                    <p className="search-banner is-error" role="alert">
                      <CircleAlert size={15} aria-hidden="true" />
                      {searchError}
                    </p>
                  ) : null}
                </div>
              </div>

              <OmniVoiceModelCard
                onApplied={(_updated: VoiceStatus) => {
                  setNotice('Voice mode now uses MiniCPM-o 5.5 for answers, speech and screen vision.')
                  void loadProviders()
                }}
              />

              <TinyAsrModelCard
                onApplied={(_updated: VoiceStatus) => {
                  setNotice('Voice mode now uses TinyASR for local speech-to-text.')
                }}
              />

              <FastVoiceCard />

              <LocalModelsCard
                onApplied={(name) => {
                  setNotice(`${name} is now your local AI provider.`)
                  void loadProviders()
                }}
              />
            </section>

            <section className="models-section" aria-label="AI model providers">
              <h3 className="models-section-title">AI model — chat, agent &amp; voice answers</h3>
              <p className="ai-muted">
                Use a paid API with your own key, or a local server. Add as many as you like and
                pick a default; voice setup can choose any of them.
              </p>

              <div className="models-provider-presets" aria-label="Provider presets">
                {PRESETS.map((preset) => (
                  <button
                    key={preset.id}
                    type="button"
                    className="ai-small-button"
                    onClick={() => beginNew(preset)}
                  >
                    {preset.label}
                  </button>
                ))}
              </div>

              {providerError ? (
                <p className="ai-error" role="alert">
                  {providerError}
                </p>
              ) : null}
              {providers.length === 0 ? (
                <p className="ai-muted">
                  No AI provider yet — pick a preset above (for example Anthropic, OpenAI or
                  Ollama) and fill in the details.
                </p>
              ) : (
                <ul className="models-provider-list">
                  {providers.map((provider) => (
                    <li
                      key={provider.id}
                      className={`models-provider-row${form?.id === provider.id ? ' is-selected' : ''}`}
                    >
                      <button
                        type="button"
                        className="models-provider-main"
                        onClick={() => beginEdit(provider)}
                      >
                        <strong>{provider.name}</strong>
                        <span>
                          {KIND_LABELS[provider.kind]} · {provider.model || 'no model'} ·{' '}
                          {provider.baseUrl}
                        </span>
                      </button>
                      <span className="models-provider-badges">
                        {provider.isDefault ? (
                          <span className="search-model-badge is-ready">
                            <CircleCheck size={12} aria-hidden="true" />
                            Default
                          </span>
                        ) : null}
                        <span className="search-model-loaded">
                          {provider.local
                            ? 'Local'
                            : provider.keyPersisted
                              ? 'Key in keychain'
                              : provider.hasKey
                                ? 'Key set'
                                : 'No key'}
                        </span>
                      </span>
                      <div className="ai-row">
                        {!provider.isDefault ? (
                          <button
                            type="button"
                            className="ai-small-button"
                            onClick={() => void makeDefault(provider)}
                          >
                            Use as default
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => beginEdit(provider)}
                        >
                          Edit
                        </button>
                        <button
                          type="button"
                          className="ai-small-button is-danger"
                          onClick={() => void removeProvider(provider)}
                        >
                          <Trash2 size={12} aria-hidden="true" /> Delete
                        </button>
                      </div>
                    </li>
                  ))}
                </ul>
              )}

              {form ? (
                <div className="ai-provider-editor models-provider-editor">
                  <div className="ai-section-head">
                    <h3>{form.id ? 'Edit provider' : 'New provider'}</h3>
                    <div className="ai-row">
                      <button
                        type="button"
                        className="ai-small-button"
                        onClick={() => {
                          setForm(null)
                          setFormError(null)
                        }}
                      >
                        Close
                      </button>
                    </div>
                  </div>
                  <div className="ai-field-grid">
                    <label className="ai-field">
                      <span>Name</span>
                      <input
                        value={form.name}
                        onChange={(event) => setForm({ ...form, name: event.target.value })}
                        placeholder="My model"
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
                              form.baseUrl === KIND_DEFAULT_URL[form.kind]
                                ? KIND_DEFAULT_URL[kind]
                                : form.baseUrl,
                          })
                        }}
                      >
                        {(Object.keys(KIND_LABELS) as AiProviderKind[]).map((kind) => (
                          <option key={kind} value={kind}>
                            {KIND_LABELS[kind]}
                          </option>
                        ))}
                      </select>
                    </label>
                  </div>
                  <label className="ai-field">
                    <span>Base URL</span>
                    <input
                      value={form.baseUrl}
                      onChange={(event) => setForm({ ...form, baseUrl: event.target.value })}
                      placeholder="https://api.example.com/v1"
                    />
                  </label>
                  <div className="ai-field-grid">
                    <label className="ai-field">
                      <span>Model</span>
                      <input
                        value={form.model}
                        onChange={(event) => setForm({ ...form, model: event.target.value })}
                        placeholder="Model id"
                      />
                    </label>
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
                  </div>
                  <div className="ai-field-grid">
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
                    <label className="ai-check">
                      <input
                        type="checkbox"
                        checked={form.isDefault}
                        onChange={(event) =>
                          setForm({ ...form, isDefault: event.target.checked })
                        }
                      />
                      <span>Use as default</span>
                    </label>
                  </div>
                  <p className="ai-provider-kind-note">
                    {form.kind === 'open_ai_compatible'
                      ? 'OpenAI-compatible endpoints include Ollama, LM Studio, llama.cpp, vLLM, OpenRouter and other hosted compatible APIs.'
                      : 'This provider uses its native Messages/GenerateContent protocol with your API key.'}
                  </p>
                  <div className="ai-row">
                    <button
                      type="button"
                      className="ai-primary-button"
                      onClick={() => void saveProvider()}
                      disabled={saving}
                    >
                      {saving ? 'Saving…' : 'Save provider'}
                    </button>
                    {form.id ? (
                      <button
                        type="button"
                        className="ai-small-button"
                        onClick={() => void testConnection()}
                        disabled={testing}
                      >
                        {testing ? (
                          <LoaderCircle className="spin" size={13} aria-hidden="true" />
                        ) : (
                          <RefreshCw size={13} aria-hidden="true" />
                        )}
                        Test connection
                      </button>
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
                        <h3>API key</h3>
                      </div>
                      <p className="ai-muted">
                        {keyStatus
                          ? keyStatus.persisted
                            ? 'Stored in the OS keychain.'
                            : 'Session-only; no keychain is available.'
                          : selectedProvider
                            ? selectedProvider.keyPersisted
                              ? 'Stored in the OS keychain.'
                              : selectedProvider.hasKey
                                ? 'Session-only (no keychain available).'
                                : 'No key configured.'
                            : 'No key configured.'}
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
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => void saveKey()}
                          disabled={!keyInput.trim()}
                        >
                          Save key
                        </button>
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => void removeKey()}
                        >
                          Clear key
                        </button>
                      </div>
                      {keyError ? (
                        <p className="ai-error" role="alert">
                          {keyError}
                        </p>
                      ) : null}
                    </div>
                  ) : (
                    <p className="ai-muted">
                      Save the provider first to add its API key and test the connection.
                    </p>
                  )}
                </div>
              ) : null}

              {notice ? (
                <p className="ai-success" role="status">
                  {notice}
                </p>
              ) : null}
              {onOpenVoiceSetup ? (
                <div className="ai-row">
                  <Button type="button" variant="outline" size="sm" onClick={onOpenVoiceSetup}>
                    Open voice setup
                  </Button>
                </div>
              ) : null}
            </section>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
