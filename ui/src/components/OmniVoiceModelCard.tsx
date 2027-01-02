import {
  CircleAlert,
  CircleCheck,
  Cpu,
  Download,
  Eye,
  FolderOpen,
  LoaderCircle,
  Play,
  Square,
  Volume2,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import {
  getOmniModelStatus,
  getOmniRuntimeSettings,
  getOmniRuntimeStatus,
  getSystemHardware,
  prepareOmniModel,
  setOmniQuant,
  setOmniRuntimeSettings,
  startOmniRuntime,
  stopOmniRuntime,
  applyOmniForVoice,
  applyOmniModelDirectory,
} from '../api'
import { Button } from './ui/button'
import type {
  OmniModelState,
  OmniModelStatus,
  OmniRuntimeSettings,
  OmniRuntimeStatus,
  SystemHardware,
  VoiceStatus,
} from '../types'

const MODEL_LABELS: Record<OmniModelState, string> = {
  missing: 'Not downloaded',
  downloading: 'Downloading',
  verifying: 'Verifying',
  ready: 'Ready',
  failed: 'Failed',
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

type BusyAction = 'model' | 'directory' | 'engine' | 'apply' | 'quant' | null

export function OmniVoiceModelCard({
  onApplied,
}: {
  onApplied?: (status: VoiceStatus) => void
}) {
  const [model, setModel] = useState<OmniModelStatus | null>(null)
  const [runtime, setRuntime] = useState<OmniRuntimeStatus | null>(null)
  const [settings, setSettings] = useState<OmniRuntimeSettings | null>(null)
  const [hardware, setHardware] = useState<SystemHardware | null>(null)
  const [directory, setDirectory] = useState('')
  const [binaryPath, setBinaryPath] = useState('')
  const [busy, setBusy] = useState<BusyAction>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const reload = useCallback(async () => {
    try {
      const [nextModel, nextRuntime, nextSettings, nextHardware] = await Promise.all([
        getOmniModelStatus(),
        getOmniRuntimeStatus(),
        getOmniRuntimeSettings(),
        getSystemHardware().catch(() => null),
      ])
      setModel(nextModel)
      setRuntime(nextRuntime)
      setSettings(nextSettings)
      setHardware(nextHardware)
      setDirectory((current) => current || nextModel.directory || '')
      setBinaryPath((current) => current || nextSettings.binaryPath || '')
    } catch (reason) {
      setActionError(errorMessage(reason))
    }
  }, [])

  useEffect(() => {
    void reload()
  }, [reload])

  const modelActive =
    model?.state === 'downloading' || model?.state === 'verifying'
  const engineActive = runtime?.state === 'starting'

  useEffect(() => {
    if (!modelActive && !engineActive) return
    const timer = window.setInterval(() => {
      void reload()
    }, 1500)
    return () => window.clearInterval(timer)
  }, [modelActive, engineActive, reload])

  const download = async () => {
    setBusy('model')
    setActionError(null)
    setNotice(null)
    try {
      const next = await prepareOmniModel()
      setModel(next)
    } catch (reason) {
      setActionError(errorMessage(reason))
      void reload()
    } finally {
      setBusy(null)
    }
  }

  const changeQuant = async (quant: string) => {
    if (!quant || quant === model?.quant) return
    setBusy('quant')
    setActionError(null)
    setNotice(null)
    try {
      setModel(await setOmniQuant(quant))
    } catch (reason) {
      setActionError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const applyDirectory = async () => {
    const path = directory.trim()
    if (!path) return
    setBusy('directory')
    setActionError(null)
    setNotice(null)
    try {
      const next = await applyOmniModelDirectory(path)
      setModel(next)
      setNotice('MiniCPM-o 5.5 is verified in that folder.')
    } catch (reason) {
      setActionError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const saveBinary = async () => {
    if (!settings) return
    setBusy('engine')
    setActionError(null)
    setNotice(null)
    try {
      const next = await setOmniRuntimeSettings({
        ...settings,
        binaryPath: binaryPath.trim(),
      })
      setSettings(next)
      setBinaryPath(next.binaryPath)
      void reload()
    } catch (reason) {
      setActionError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const startEngine = async () => {
    setBusy('engine')
    setActionError(null)
    setNotice(null)
    try {
      if (settings && binaryPath.trim() !== settings.binaryPath) {
        await setOmniRuntimeSettings({ ...settings, binaryPath: binaryPath.trim() })
      }
      const next = await startOmniRuntime()
      setRuntime(next)
    } catch (reason) {
      setActionError(errorMessage(reason))
      void reload()
    } finally {
      setBusy(null)
    }
  }

  const stopEngine = async () => {
    setBusy('engine')
    setActionError(null)
    setNotice(null)
    try {
      const next = await stopOmniRuntime()
      setRuntime(next)
    } catch (reason) {
      setActionError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const applyForVoice = async () => {
    setBusy('apply')
    setActionError(null)
    setNotice(null)
    try {
      const updated = await applyOmniForVoice()
      onApplied?.(updated)
      setNotice('Voice mode now uses MiniCPM-o 5.5 for answers, speech and screen vision.')
    } catch (reason) {
      setActionError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const state = model?.state ?? 'missing'
  // Until the status has loaded, do not claim the model is missing: it may be
  // downloaded already and a failed status request must not offer a 22 GB
  // download again.
  const displayState = model ? state : actionError ? 'failed' : 'downloading'
  const statusLabel = model
    ? MODEL_LABELS[state]
    : actionError
      ? 'Unavailable'
      : 'Checking…'
  const percent =
    model && model.totalBytes > 0
      ? Math.min(100, Math.round((model.bytesDownloaded / model.totalBytes) * 100))
      : 0
  const selectedQuant = model?.quants.find((quant) => quant.id === model.quant)
  const recommendedQuant = model?.quants.find(
    (quant) => quant.id === hardware?.recommendedQuant,
  )
  const engineBusy = runtime?.state === 'starting' || runtime?.state === 'ready'

  return (
    <div className="omni-model" aria-label="MiniCPM-o 5.5 voice model">
      {notice ? (
        <p className="omni-model-notice" role="status">
          <CircleCheck size={14} aria-hidden="true" />
          {notice}
        </p>
      ) : null}
      {actionError ? (
        <p className="search-banner is-error" role="alert">
          <CircleAlert size={15} aria-hidden="true" />
          {actionError}
        </p>
      ) : null}
      <div className="omni-model-columns">
        <div className="omni-model-block">
          <div className="omni-model-block-head">
            <span className="omni-model-icon" aria-hidden="true">
              <Volume2 size={15} />
            </span>
            <div>
              <h3 className="omni-model-title">MiniCPM-o 5.5</h3>
              <p className="omni-model-subtitle">
                Uncensored omni voice model · sees, listens and speaks
              </p>
            </div>
          </div>

          <div className="search-model-state">
            <span
              className={`search-model-badge is-${displayState}`}
              data-state={displayState}
            >
              {displayState === 'ready' ? (
                <CircleCheck size={14} aria-hidden="true" />
              ) : displayState === 'downloading' || displayState === 'verifying' ? (
                <LoaderCircle size={14} aria-hidden="true" className="index-spin" />
              ) : (
                <Download size={14} aria-hidden="true" />
              )}
              {statusLabel}
            </span>
            {model ? (
              <span className="search-model-loaded">{formatBytes(model.totalBytes)}</span>
            ) : null}
          </div>

          {model?.state === 'downloading' || model?.state === 'verifying' ? (
            <div className="search-model-progress" aria-live="polite">
              <div
                className="search-progress"
                role="progressbar"
                aria-label="MiniCPM-o download progress"
                aria-valuemin={0}
                aria-valuemax={model.totalBytes}
                aria-valuenow={Math.min(model.bytesDownloaded, model.totalBytes)}
              >
                <span style={{ width: `${percent}%` }} />
              </div>
              <span>
                {formatBytes(model.bytesDownloaded)} / {formatBytes(model.totalBytes)} · {percent}%
              </span>
            </div>
          ) : null}

          {model?.state === 'failed' && model.error ? (
            <p className="search-banner is-error" role="alert">
              <CircleAlert size={15} aria-hidden="true" />
              {model.error}
            </p>
          ) : null}

          {model && model.quants.length > 0 ? (
            <div className="omni-quant">
              <label htmlFor="omni-model-quant">Model quant</label>
              <select
                id="omni-model-quant"
                value={model.quant}
                disabled={!model || busy !== null || modelActive || engineBusy}
                onChange={(event) => void changeQuant(event.target.value)}
              >
                {model.quants.map((quant) => (
                  <option key={quant.id} value={quant.id}>
                    {quant.label} · {formatBytes(quant.totalBytes)}
                    {quant.id === hardware?.recommendedQuant ? ' · Recommended' : ''}
                  </option>
                ))}
              </select>
              {selectedQuant ? (
                <p className="omni-model-subtitle">
                  {selectedQuant.note}
                  {engineBusy ? ' Stop the local engine to change the quant.' : ''}
                </p>
              ) : null}
            </div>
          ) : null}

          {hardware ? (
            <div className="omni-hardware" aria-label="Computer recommendation">
              <p>
                <strong>This computer:</strong> {hardware.cpu}
                {hardware.cores > 0 ? ` (${hardware.cores} threads)` : ''} ·{' '}
                {formatBytes(hardware.memoryBytes)} RAM
                {hardware.gpu
                  ? ` · ${hardware.gpu}${
                      hardware.unified
                        ? ` (${formatBytes(hardware.gpuMemoryBytes)} unified)`
                        : hardware.gpuMemoryBytes > 0
                          ? ` (${formatBytes(hardware.gpuMemoryBytes)} VRAM)`
                          : ''
                    }`
                  : ''}{' '}
                · {formatBytes(hardware.diskFreeBytes)} free disk
              </p>
              <p>
                <strong>Recommended:</strong> {hardware.recommendation}
                {recommendedQuant && recommendedQuant.id !== model?.quant
                  ? ` (You have ${selectedQuant?.label ?? model?.quant} selected.)`
                  : ''}
              </p>
            </div>
          ) : null}

          {model && state !== 'ready' && state !== 'downloading' && state !== 'verifying' ? (
            <div className="omni-model-actions">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void download()}
                disabled={busy !== null}
              >
                <Download size={14} aria-hidden="true" />
                {busy === 'model'
                  ? 'Downloading…'
                  : state === 'failed'
                    ? 'Retry download'
                    : 'Download model'}
              </Button>
            </div>
          ) : null}

          <form
            className="search-directory"
            onSubmit={(event) => {
              event.preventDefault()
              void applyDirectory()
            }}
          >
            <label htmlFor="omni-model-directory">Model directory</label>
            <div className="search-directory-row">
              <input
                id="omni-model-directory"
                value={directory}
                onChange={(event) => setDirectory(event.target.value)}
                placeholder="/path/to/minicpm-o-5-5"
                aria-label="MiniCPM-o model directory"
                autoComplete="off"
                spellCheck={false}
              />
              <Button
                type="submit"
                variant="outline"
                size="sm"
                disabled={busy !== null || directory.trim().length === 0}
              >
                <FolderOpen size={14} aria-hidden="true" />
                {busy === 'directory' ? 'Verifying…' : 'Use directory'}
              </Button>
            </div>
          </form>

          {model ? (
            <div className="search-model-attribution">
              <p className="search-model-id">{model.modelId}</p>
              <p>
                {model.license} · {model.source}
              </p>
              <p className="search-model-version" title={model.version}>
                {model.version}
              </p>
            </div>
          ) : null}
        </div>

        <div className="omni-model-block">
          <div className="omni-model-block-head">
            <span className="omni-model-icon" aria-hidden="true">
              <Cpu size={15} />
            </span>
            <div>
              <h3 className="omni-model-title">Local engine</h3>
              <p className="omni-model-subtitle">
                llama-omni-server + Elucid bridge on this machine
              </p>
            </div>
          </div>

          <div className="omni-engine-state">
            <span
              className={`search-model-badge is-${runtime?.ready ? 'ready' : runtime?.state === 'failed' ? 'failed' : runtime?.state === 'starting' ? 'downloading' : 'missing'}`}
              data-state={runtime?.state ?? 'stopped'}
            >
              {runtime?.state === 'starting' ? (
                <LoaderCircle size={14} aria-hidden="true" className="index-spin" />
              ) : runtime?.ready ? (
                <CircleCheck size={14} aria-hidden="true" />
              ) : (
                <Square size={12} aria-hidden="true" />
              )}
              {runtime?.state === 'ready'
                ? 'Engine running'
                : runtime?.state === 'starting'
                  ? 'Starting engine…'
                  : runtime?.state === 'failed'
                    ? 'Engine failed'
                    : 'Engine stopped'}
            </span>
            {runtime?.endpoint ? (
              <span className="omni-engine-endpoint">{runtime.endpoint}</span>
            ) : null}
          </div>

          {runtime?.error ? (
            <p className="search-banner is-error" role="alert">
              <CircleAlert size={15} aria-hidden="true" />
              {runtime.error}
            </p>
          ) : null}

          <form
            className="search-directory"
            onSubmit={(event) => {
              event.preventDefault()
              void saveBinary()
            }}
          >
            <label htmlFor="omni-engine-binary">Engine binary</label>
            <div className="search-directory-row">
              <input
                id="omni-engine-binary"
                value={binaryPath}
                onChange={(event) => setBinaryPath(event.target.value)}
                placeholder="/path/to/llama-omni-server"
                aria-label="llama-omni-server binary path"
                autoComplete="off"
                spellCheck={false}
              />
              <Button
                type="submit"
                variant="outline"
                size="sm"
                disabled={busy !== null || binaryPath.trim().length === 0}
              >
                Save
              </Button>
            </div>
          </form>

          <p className="agent-hint">
            The engine loads the downloaded MiniCPM-o weights and serves chat, speech and
            vision to Elucid on a loopback address only.
          </p>

          <div className="omni-model-actions">
            {runtime?.state === 'starting' || runtime?.ready ? (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void stopEngine()}
                disabled={busy !== null}
              >
                <Square size={13} aria-hidden="true" />
                {busy === 'engine' ? 'Stopping…' : 'Stop engine'}
              </Button>
            ) : (
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void startEngine()}
                disabled={busy !== null || state !== 'ready'}
              >
                <Play size={13} aria-hidden="true" />
                {busy === 'engine' ? 'Starting…' : 'Start engine'}
              </Button>
            )}
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void applyForVoice()}
              disabled={busy !== null || !runtime?.ready}
            >
              <Eye size={14} aria-hidden="true" />
              {busy === 'apply' ? 'Applying…' : 'Use for voice'}
            </Button>
          </div>
        </div>
      </div>

    </div>
  )
}
