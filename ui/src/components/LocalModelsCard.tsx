import {
  CircleAlert,
  CircleCheck,
  Cpu,
  Download,
  LoaderCircle,
  Play,
  Square,
} from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import {
  downloadLocalModel,
  getLocalModelsStatus,
  setLocalModelBinaryPath,
  stopLocalModel,
  applyLocalModel,
  type LocalModelsStatus,
  type LocalQuantView,
} from '../api'
import { Button } from './ui/button'

export type LocalModelsCardProps = {
  onApplied?: (modelName: string) => void
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The local model runtime reported an unexpected error.'
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 GB'
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`
  return `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`
}

function stateLabel(quant: LocalQuantView): string {
  switch (quant.state) {
    case 'ready':
      return 'Ready'
    case 'downloading':
      return 'Downloading'
    case 'verifying':
      return 'Verifying'
    case 'failed':
      return 'Download failed'
    default:
      return 'Not downloaded'
  }
}

export function LocalModelsCard({ onApplied }: LocalModelsCardProps) {
  const [status, setStatus] = useState<LocalModelsStatus | null>(null)
  const [selected, setSelected] = useState<Record<string, string>>({})
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [binaryInput, setBinaryInput] = useState('')
  const autoUseRef = useRef<string | null>(null)
  const binaryInitialized = useRef(false)

  const startUsing = useCallback(
    async (modelId: string, quantId: string) => {
      setBusy(`use:${modelId}:${quantId}`)
      setError(null)
      setNotice(null)
      try {
        const next = await applyLocalModel(modelId, quantId)
        setStatus(next)
        const model = next.models.find((item) => item.id === modelId)
        const name = model?.name ?? modelId
        setNotice(
          `${name} is loading in llama-server and is now your default local AI provider. You can pick it in the Agent panel too.`,
        )
        onApplied?.(name)
      } catch (reason) {
        autoUseRef.current = null
        setError(errorMessage(reason))
      } finally {
        setBusy(null)
      }
    },
    [onApplied],
  )

  const maybeAutoUse = useCallback(
    (next: LocalModelsStatus) => {
      const auto = autoUseRef.current
      if (!auto) return
      const [modelId, quantId] = auto.split('|')
      const model = next.models.find((item) => item.id === modelId)
      const quant = model?.quants.find((item) => item.id === quantId)
      if (quant?.state === 'failed') {
        autoUseRef.current = null
        return
      }
      if (quant?.downloaded && quant.state === 'ready') {
        autoUseRef.current = null
        void startUsing(modelId, quantId)
      }
    },
    [startUsing],
  )

  const refresh = useCallback(async () => {
    try {
      const next = await getLocalModelsStatus()
      setStatus(next)
      if (!binaryInitialized.current && next.server.binaryPath) {
        binaryInitialized.current = true
        setBinaryInput(next.server.binaryPath)
      }
      setSelected((current) => {
        let changed = false
        const merged = { ...current }
        for (const model of next.models) {
          const existing = merged[model.id]
          if (!existing || !model.quants.some((quant) => quant.id === existing)) {
            merged[model.id] =
              model.quants.find((quant) => quant.recommended)?.id ??
              model.quants[0]?.id ??
              ''
            changed = true
          }
        }
        return changed ? merged : current
      })
      setError(null)
      maybeAutoUse(next)
    } catch (reason) {
      setError(errorMessage(reason))
    }
  }, [maybeAutoUse])

  useEffect(() => {
    void refresh()
  }, [refresh])

  const active = status
    ? status.models.some((model) =>
        model.quants.some(
          (quant) =>
            quant.state === 'downloading' || quant.state === 'verifying',
        ),
      ) || status.server.state === 'starting'
    : false

  useEffect(() => {
    if (!active) return
    const timer = window.setInterval(() => {
      void refresh()
    }, 1500)
    return () => window.clearInterval(timer)
  }, [active, refresh])

  async function download(
    modelId: string,
    quantId: string,
    useAfterDownload: boolean,
  ) {
    if (busy !== null) return
    setBusy(`download:${modelId}:${quantId}`)
    setError(null)
    setNotice(null)
    autoUseRef.current = useAfterDownload ? `${modelId}|${quantId}` : null
    try {
      const next = await downloadLocalModel(modelId, quantId)
      setStatus(next)
      setNotice(
        useAfterDownload
          ? 'Download started. It will switch to this local provider as soon as the model is verified and ready.'
          : 'Download started.',
      )
      if (useAfterDownload) maybeAutoUse(next)
    } catch (reason) {
      autoUseRef.current = null
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function saveBinaryPath() {
    if (busy !== null) return
    setBusy('binary')
    setError(null)
    setNotice(null)
    try {
      const next = await setLocalModelBinaryPath(binaryInput)
      setStatus(next)
      setNotice('llama-server binary path saved.')
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function stopLocal() {
    if (busy !== null) return
    setBusy('stop')
    setError(null)
    setNotice(null)
    try {
      const next = await stopLocalModel()
      setStatus(next)
      setNotice('Local model stopped.')
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const hardware = status?.hardware ?? null
  const recommendation = status?.recommendation ?? null
  const server = status?.server ?? null
  const serverRunning = server?.state === 'starting' || server?.state === 'ready'
  const recommendedModel = recommendation
    ? status?.models.find((model) => model.id === recommendation.modelId)
    : undefined
  const recommendedQuant = recommendedModel?.quants.find(
    (quant) => quant.id === recommendation?.quantId,
  )
  const recommendedRunning =
    serverRunning &&
    server?.modelId === recommendation?.modelId &&
    server?.quantId === recommendation?.quantId

  return (
    <div className="omni-model local-models" aria-label="Local uncensored models">
      <div className="omni-model-block-head">
        <span className="omni-model-icon" aria-hidden="true">
          <Cpu size={15} />
        </span>
        <div>
          <h3 className="omni-model-title">Local uncensored models</h3>
          <p className="omni-model-subtitle">
            Pick a current uncensored GGUF model and run it fully on this
            computer with llama-server. Models marked Vision include an image
            projector (mmproj) so the agent can see screenshots and photos. No
            cloud key or internet connection is needed after download.
          </p>
        </div>
      </div>

      {notice ? (
        <p className="omni-model-notice" role="status">
          <CircleCheck size={14} aria-hidden="true" />
          {notice}
        </p>
      ) : null}
      {error ? (
        <p className="search-banner is-error" role="alert">
          <CircleAlert size={15} aria-hidden="true" />
          {error}
        </p>
      ) : null}

      {hardware && recommendation && recommendedModel && recommendedQuant ? (
        <div className="omni-hardware" aria-label="Local model recommendation">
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
            <strong>Recommended:</strong> {recommendation.modelName} ·{' '}
            {recommendation.quantLabel} ({formatBytes(recommendation.totalBytes)}).{' '}
            {recommendation.reason}
          </p>
          <div className="omni-model-actions">
            {recommendedRunning ? (
              <Button variant="secondary" size="sm" disabled>
                <CircleCheck size={14} aria-hidden="true" />
                Recommended model is running
              </Button>
            ) : recommendedQuant.downloaded ? (
              <Button
                size="sm"
                disabled={busy !== null}
                onClick={() =>
                  void startUsing(
                    recommendation.modelId,
                    recommendation.quantId,
                  )
                }
              >
                <Play size={14} aria-hidden="true" />
                Use recommended locally
              </Button>
            ) : (
              <Button
                size="sm"
                disabled={busy !== null}
                onClick={() =>
                  void download(
                    recommendation.modelId,
                    recommendation.quantId,
                    true,
                  )
                }
              >
                <Download size={14} aria-hidden="true" />
                Download &amp; use recommended
              </Button>
            )}
            {serverRunning ? (
              <Button
                variant="outline"
                size="sm"
                disabled={busy !== null}
                onClick={() => void stopLocal()}
              >
                <Square size={13} aria-hidden="true" />
                Stop local model
              </Button>
            ) : null}
          </div>
        </div>
      ) : null}

      {server && server.state !== 'stopped' ? (
        <p
          className={
            server.state === 'failed' ? 'search-banner is-error' : 'omni-model-subtitle'
          }
          role={server.state === 'failed' ? 'alert' : 'status'}
        >
          {server.state === 'starting' ? (
            <>
              <LoaderCircle size={13} aria-hidden="true" className="index-spin" />{' '}
            </>
          ) : null}
          {server.state === 'failed'
            ? `Local server failed: ${server.error ?? 'unknown error'}`
            : server.state === 'ready'
              ? `Local server ready: ${server.modelName ?? server.modelId} · ${server.endpoint ?? ''}`
              : `Loading ${server.modelName ?? server.modelId} in llama-server…`}
        </p>
      ) : null}
      {server?.binaryPath ? (
        <p className="omni-model-subtitle">
          llama-server: {server.binaryPath} · log: {server.logPath}
        </p>
      ) : null}

      <form
        className="local-model-binary"
        onSubmit={(event) => {
          event.preventDefault()
          void saveBinaryPath()
        }}
      >
        <label htmlFor="local-model-binary">llama-server binary</label>
        <div className="local-model-actions">
          <input
            id="local-model-binary"
            value={binaryInput}
            onChange={(event) => setBinaryInput(event.target.value)}
            placeholder="/path/to/llama-server"
            autoComplete="off"
            spellCheck={false}
          />
          <Button
            type="submit"
            variant="outline"
            size="sm"
            disabled={busy !== null}
          >
            Save path
          </Button>
        </div>
        <p className="omni-model-subtitle">
          Install llama.cpp (which provides llama-server) or point to its binary.
          When left blank Elucid searches PATH and common install folders.
        </p>
      </form>

      {status ? (
        <div className="local-model-list">
          {status.models.map((model) => {
            const quantId =
              selected[model.id] ??
              model.quants.find((quant) => quant.recommended)?.id ??
              model.quants[0]?.id ??
              ''
            const quant =
              model.quants.find((item) => item.id === quantId) ??
              model.quants[0]
            if (!quant) return null
            const percent =
              quant.totalBytes > 0
                ? Math.min(
                    100,
                    Math.round(
                      (quant.bytesDownloaded / quant.totalBytes) * 100,
                    ),
                  )
                : 0
            const working =
              quant.state === 'downloading' || quant.state === 'verifying'
            const runningHere =
              serverRunning &&
              server?.modelId === model.id &&
              server?.quantId === quant.id
            const isBusy = busy !== null
            return (
              <article
                key={model.id}
                className="omni-model local-model-card"
                aria-label={`Local model ${model.name}`}
              >
                <div className="local-model-head">
                  <h4 className="omni-model-title">{model.name}</h4>
                  <span className="search-model-loaded">{model.params}</span>
                  {model.vision ? (
                    <span
                      className="search-model-loaded"
                      title={`Includes an image projector (${formatBytes(model.visionBytes)}) for vision input.`}
                    >
                      Vision · {formatBytes(model.visionBytes)}
                    </span>
                  ) : null}
                </div>
                <p className="omni-model-subtitle">{model.description}</p>
                <p className="local-model-source">
                  {model.source} · {model.license} · {model.contextTokens / 1024}K
                  context
                </p>

                <div className="omni-quant">
                  <label htmlFor={`local-quant-${model.id}`}>
                    Quant for {model.name}
                  </label>
                  <select
                    id={`local-quant-${model.id}`}
                    value={quant.id}
                    disabled={isBusy || working}
                    onChange={(event) =>
                      setSelected((current) => ({
                        ...current,
                        [model.id]: event.target.value,
                      }))
                    }
                  >
                    {model.quants.map((item) => (
                      <option key={item.id} value={item.id}>
                        {item.label} · {formatBytes(item.totalBytes)}
                        {item.recommended ? ' · Recommended' : ''}
                        {item.downloaded ? ' · Downloaded' : ''}
                        {!item.fitMemory ? ' · needs more memory' : ''}
                      </option>
                    ))}
                  </select>
                  <p className="omni-model-subtitle">{quant.note}</p>
                </div>

                <div className="search-model-state">
                  <span
                    className={`search-model-badge is-${quant.state === 'failed' ? 'failed' : quant.state === 'missing' ? 'missing' : quant.state}`}
                    data-state={quant.state}
                  >
                    {quant.state === 'ready' ? (
                      <CircleCheck size={14} aria-hidden="true" />
                    ) : working ? (
                      <LoaderCircle
                        size={14}
                        aria-hidden="true"
                        className="index-spin"
                      />
                    ) : (
                      <Download size={14} aria-hidden="true" />
                    )}
                    {stateLabel(quant)}
                  </span>
                  <span className="search-model-loaded">
                    {formatBytes(quant.totalBytes)}
                    {!quant.fitMemory ? ' · may exceed memory' : ''}
                    {!quant.fitDisk ? ' · needs more disk' : ''}
                  </span>
                </div>

                {working ? (
                  <div className="search-model-progress" aria-live="polite">
                    <div
                      className="search-progress"
                      role="progressbar"
                      aria-label={`${model.name} download progress`}
                      aria-valuemin={0}
                      aria-valuemax={quant.totalBytes}
                      aria-valuenow={Math.min(
                        quant.bytesDownloaded,
                        quant.totalBytes,
                      )}
                    >
                      <span style={{ width: `${percent}%` }} />
                    </div>
                    <span>
                      {formatBytes(quant.bytesDownloaded)} /{' '}
                      {formatBytes(quant.totalBytes)} · {percent}%
                    </span>
                  </div>
                ) : null}

                {quant.state === 'failed' && quant.error ? (
                  <p className="search-banner is-error" role="alert">
                    <CircleAlert size={15} aria-hidden="true" />
                    {quant.error}
                  </p>
                ) : null}

                <div className="local-model-actions">
                  {runningHere ? (
                    <Button variant="secondary" size="sm" disabled>
                      <CircleCheck size={14} aria-hidden="true" />
                      Running locally
                    </Button>
                  ) : quant.downloaded ? (
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={isBusy}
                      onClick={() => void startUsing(model.id, quant.id)}
                    >
                      <Play size={14} aria-hidden="true" />
                      Use locally
                    </Button>
                  ) : (
                    <>
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={isBusy || working}
                        onClick={() => void download(model.id, quant.id, true)}
                      >
                        <Download size={14} aria-hidden="true" />
                        {quant.state === 'failed'
                          ? 'Retry download & use'
                          : 'Download & use'}
                      </Button>
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={isBusy || working}
                        onClick={() => void download(model.id, quant.id, false)}
                      >
                        Download only
                      </Button>
                    </>
                  )}
                </div>
              </article>
            )
          })}
        </div>
      ) : (
        <p className="omni-model-subtitle" role="status">
          Reading the local model catalog…
        </p>
      )}
    </div>
  )
}
