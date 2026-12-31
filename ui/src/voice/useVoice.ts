import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import {
  captureCamera,
  getAiProviders,
  getOmniRuntimeStatus,
  getVoiceStatus,
  setVoiceSettings,
  startOmniRuntime,
} from '../api'
import type { AiProvider, VoiceStatus } from '../types'
import { Conversation, errorMessage } from './conversation'
import type { ConversationOptions } from './conversation'
import { readVoicePreferences, writeVoicePreferences } from './preferences'
import type { VoicePreferences } from './preferences'
import { defaultProvider } from './runtime'

const ENGINE_POLL_MS = 1_000
const ENGINE_PATIENCE_MS = 6 * 60_000

export function isLocalOmni(provider: AiProvider | null): boolean {
  return provider?.name === 'Local MiniCPM-o 5.5' || provider?.model === 'minicpm-o-5.5'
}

/** Start the local model when it is there and not running. */
async function startLocalModel(isOver: () => boolean): Promise<void> {
  let runtime = await getOmniRuntimeStatus()
  if (runtime.ready || runtime.model.state !== 'ready') return
  if (runtime.state !== 'starting') runtime = await startOmniRuntime()
  const until = Date.now() + ENGINE_PATIENCE_MS
  while (!isOver() && !runtime.ready && runtime.state !== 'failed' && Date.now() < until) {
    await new Promise((resolve) => window.setTimeout(resolve, ENGINE_POLL_MS))
    runtime = await getOmniRuntimeStatus()
  }
  if (!isOver() && !runtime.ready) {
    throw new Error(runtime.error || 'The local voice engine did not start.')
  }
}

/** Everything the bar and the setup page share. */
export function useVoice({ onExit, startModel }: { onExit: () => void; startModel: boolean }) {
  const [providers, setProviders] = useState<AiProvider[]>([])
  const [providerId, setProviderId] = useState<string | null>(null)
  const [status, setStatus] = useState<VoiceStatus | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [preferences, setPreferences] = useState<VoicePreferences>(readVoicePreferences)
  const [startingModel, setStartingModel] = useState(false)
  const [includeCamera, setIncludeCameraState] = useState(false)
  const [cameraBusy, setCameraBusy] = useState(false)
  const [cameraPreview, setCameraPreview] = useState<{ dataUrl: string; deviceName: string; capturedAtMs: number } | null>(null)
  const cameraPreviewRef = useRef(cameraPreview)
  cameraPreviewRef.current = cameraPreview

  const provider = providers.find((item) => item.id === providerId) ?? null
  const includeScreen = Boolean(status?.settings?.includeScreen)

  const modelReady = useRef<Promise<void>>(Promise.resolve())
  const options: ConversationOptions = {
    provider,
    consentRemote: preferences.consentRemote,
    includeScreen,
    includeCamera,
    getCameraFrame: () => cameraPreviewRef.current,
    onCameraFrame: (snap) => setCameraPreview(snap),
    speak: preferences.speak,
    ready: () => modelReady.current,
    onExit,
  }
  const [conversation] = useState(() => new Conversation(options))
  useEffect(() => {
    conversation.configure(options)
  })
  const state = useSyncExternalStore(conversation.subscribe, conversation.getState)

  const reload = useCallback(async (preferredEndpoint?: string) => {
    try {
      const [nextProviders, nextStatus] = await Promise.all([getAiProviders(), getVoiceStatus()])
      setProviders(nextProviders)
      setStatus(nextStatus)
      setProviderId((current) => {
        const preferred = preferredEndpoint
          ? nextProviders.find((item) => item.baseUrl === preferredEndpoint || isLocalOmni(item))
          : undefined
        const kept = nextProviders.find((item) => item.id === current)
        return (preferred ?? kept ?? defaultProvider(nextProviders))?.id ?? null
      })
      setLoadError(null)
    } catch (reason) {
      setLoadError(errorMessage(reason))
    }
  }, [])

  useEffect(() => {
    void reload()
  }, [reload])

  const needsLocalModel = startModel && isLocalOmni(provider)
  useEffect(() => {
    if (!needsLocalModel) return
    let over = false
    setStartingModel(true)
    const starting = startLocalModel(() => over)
    modelReady.current = starting
    starting
      .catch((reason: unknown) => {
        if (!over) setLoadError(errorMessage(reason))
      })
      .finally(() => {
        if (!over) setStartingModel(false)
      })
    return () => {
      over = true
    }
  }, [needsLocalModel])

  const changePreferences = useCallback((change: Partial<VoicePreferences>) => {
    setPreferences((current) => {
      const next = { ...current, ...change }
      writeVoicePreferences(next)
      return next
    })
  }, [])

  const setIncludeScreen = useCallback(
    async (next: boolean) => {
      if (!status) return
      try {
        setStatus(await setVoiceSettings({ ...status.settings, includeScreen: next }))
      } catch (reason) {
        setLoadError(errorMessage(reason))
      }
    },
    [status],
  )

  const allowRemote = useCallback(() => {
    changePreferences({ consentRemote: true })
    conversation.allow({ ...options, consentRemote: true })
    // `options` is rebuilt on every render; the latest one is meant.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [changePreferences, conversation, provider, includeScreen, preferences.speak])

  const snapCamera = useCallback(async () => {
    setCameraBusy(true)
    try {
      const snap = await captureCamera()
      setCameraPreview(snap)
      setLoadError(null)
    } catch (reason) {
      setLoadError(errorMessage(reason))
    } finally {
      setCameraBusy(false)
    }
  }, [])

  const setIncludeCamera = useCallback(
    async (next: boolean) => {
      setIncludeCameraState(next)
      if (!next) {
        setCameraPreview(null)
        return
      }
      await snapCamera()
    },
    [snapCamera],
  )

  return {
    providers,
    setProviders,
    provider,
    setProviderId,
    status,
    setStatus,
    loadError,
    preferences,
    changePreferences,
    includeScreen,
    setIncludeScreen,
    includeCamera,
    setIncludeCamera,
    cameraPreview,
    cameraBusy,
    snapCamera,
    startingModel,
    conversation,
    state,
    reload,
    allowRemote,
  }
}
