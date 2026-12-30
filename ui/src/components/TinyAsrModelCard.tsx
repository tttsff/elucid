import {
  CircleAlert,
  CircleCheck,
  Download,
  ExternalLink,
  LoaderCircle,
  Mic,
  Plus,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import {
  applyTinyAsrForVoice,
  getTinyAsrStatus,
  openExternal,
  prepareTinyAsrModel,
} from '../api'
import { Button } from './ui/button'
import type { TinyAsrState, TinyAsrStatus, VoiceStatus } from '../types'

const STATE_LABELS: Record<TinyAsrState, string> = {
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

type BusyAction = 'default' | 'pack' | 'apply' | null

export function TinyAsrModelCard({
  onApplied,
}: {
  onApplied?: (status: VoiceStatus) => void
}) {
  const [status, setStatus] = useState<TinyAsrStatus | null>(null)
  const [busy, setBusy] = useState<BusyAction>(null)
  const [pack, setPack] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const reload = useCallback(async () => {
    try {
      setStatus(await getTinyAsrStatus())
    } catch (reason) {
      setError(errorMessage(reason))
    }
  }, [])

  useEffect(() => {
    void reload()
  }, [reload])

  const active = status?.state === 'downloading' || status?.state === 'verifying'
  useEffect(() => {
    if (!active) return
    const timer = window.setInterval(() => {
      void reload()
    }, 1500)
    return () => window.clearInterval(timer)
  }, [active, reload])

  const downloadDefault = async () => {
    setBusy('default')
    setError(null)
    setNotice(null)
    try {
      const next = await prepareTinyAsrModel()
      setStatus(next)
      setNotice('TinyASR is ready for local speech-to-text.')
    } catch (reason) {
      setError(errorMessage(reason))
      void reload()
    } finally {
      setBusy(null)
    }
  }

  const downloadPack = async () => {
    if (!pack) return
    setBusy('pack')
    setError(null)
    setNotice(null)
    try {
      const next = await prepareTinyAsrModel(pack)
      setStatus(next)
      setNotice(`Language pack ${pack} is ready.`)
    } catch (reason) {
      setError(errorMessage(reason))
      void reload()
    } finally {
      setBusy(null)
    }
  }

  const applyForVoice = async () => {
    setBusy('apply')
    setError(null)
    setNotice(null)
    try {
      const updated = await applyTinyAsrForVoice()
      onApplied?.(updated)
      setStatus(await getTinyAsrStatus())
      setNotice('Voice mode now uses TinyASR for speech-to-text.')
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const state = status?.state ?? 'missing'
  const percent =
    status && status.totalBytes > 0
      ? Math.min(100, Math.round((status.bytesDownloaded / status.totalBytes) * 100))
      : 0
  const missingDefault =
    status !== null &&
    !status.packs.filter((item) => item.default).every((item) => item.installed)
  const selectablePacks = status?.packs.filter((item) => !item.installed) ?? []
  const ready = state === 'ready'

  return (
    <div className="omni-model" aria-label="TinyASR speech-to-text model">
      <div className="omni-model-block">
        <div className="omni-model-block-head">
          <span className="omni-model-icon" aria-hidden="true">
            <Mic size={15} />
          </span>
          <div>
            <h3 className="omni-model-title">TinyASR</h3>
            <p className="omni-model-subtitle">
              Fast local speech-to-text · 75 languages · tiny downloads
            </p>
          </div>
        </div>

        <div className="search-model-state">
          <span className={`search-model-badge is-${state}`} data-state={state}>
            {state === 'ready' ? (
              <CircleCheck size={14} aria-hidden="true" />
            ) : state === 'downloading' || state === 'verifying' ? (
              <LoaderCircle size={14} aria-hidden="true" className="index-spin" />
            ) : (
              <Download size={14} aria-hidden="true" />
            )}
            {STATE_LABELS[state]}
          </span>
          {status ? (
            <span className="search-model-loaded">
              {formatBytes(status.totalBytes)} default bundle
            </span>
          ) : null}
          {status?.active ? (
            <span className="search-model-badge is-ready" data-state="active">
              <CircleCheck size={14} aria-hidden="true" />
              In use for speech input
            </span>
          ) : null}
        </div>

        {state === 'downloading' || state === 'verifying' ? (
          <div className="search-model-progress" aria-live="polite">
            <div
              className="search-progress"
              role="progressbar"
              aria-label="TinyASR download progress"
              aria-valuemin={0}
              aria-valuemax={status?.totalBytes ?? 0}
              aria-valuenow={Math.min(status?.bytesDownloaded ?? 0, status?.totalBytes ?? 0)}
            >
              <span style={{ width: `${percent}%` }} />
            </div>
            <span>
              {formatBytes(status?.bytesDownloaded ?? 0)} / {formatBytes(status?.totalBytes ?? 0)} ·{' '}
              {percent}%
            </span>
          </div>
        ) : null}

        {state === 'failed' && status?.error ? (
          <p className="search-banner is-error" role="alert">
            <CircleAlert size={15} aria-hidden="true" />
            {status.error}
          </p>
        ) : null}

        <div className="omni-model-actions">
          {state !== 'downloading' && state !== 'verifying' && (!ready || missingDefault) ? (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void downloadDefault()}
              disabled={busy !== null}
            >
              <Download size={14} aria-hidden="true" />
              {busy === 'default' ? 'Downloading…' : 'Download TinyASR'}
            </Button>
          ) : null}
          {status?.active ? null : (
            <Button
              variant={ready ? 'secondary' : 'outline'}
              size="sm"
              onClick={() => void applyForVoice()}
              disabled={busy !== null || !ready}
            >
              <Mic size={14} aria-hidden="true" />
              {busy === 'apply' ? 'Applying…' : 'Use TinyASR for speech input'}
            </Button>
          )}
          {status ? (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => void openExternal(status.pageUrl)}
            >
              <ExternalLink size={14} aria-hidden="true" />
              Model page
            </Button>
          ) : null}
        </div>

        {status ? (
          <>
            <div className="search-directory">
              <label htmlFor="tinyasr-language-pack">Language packs</label>
              <p className="search-model-loaded">
                {status.installedPacks.length > 0
                  ? `Installed: ${status.installedPacks.join(', ')}`
                  : 'No language pack installed yet'}
              </p>
              <div className="search-directory-row">
                <select
                  id="tinyasr-language-pack"
                  className="control-input"
                  value={pack}
                  onChange={(event) => setPack(event.target.value)}
                >
                  <option value="">Add a language pack…</option>
                  {selectablePacks.map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.languages.join('/')} · {item.id} ({formatBytes(item.bytes)})
                    </option>
                  ))}
                </select>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={busy !== null || !pack}
                  onClick={() => void downloadPack()}
                >
                  <Plus size={14} aria-hidden="true" />
                  {busy === 'pack' ? 'Downloading…' : 'Add pack'}
                </Button>
              </div>
            </div>

            <div className="search-model-attribution">
              <p className="search-model-id">{status.modelId}</p>
              <p>
                {status.license} · {status.source}
              </p>
              <p className="search-model-version" title={status.version}>
                {status.version}
              </p>
            </div>
          </>
        ) : null}

        {notice ? (
          <p className="ai-success" role="status">
            {notice}
          </p>
        ) : null}
        {error ? (
          <p className="search-banner is-error" role="alert">
            <CircleAlert size={15} aria-hidden="true" />
            {error}
          </p>
        ) : null}
      </div>
    </div>
  )
}
