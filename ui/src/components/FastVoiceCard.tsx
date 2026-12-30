import {
  CircleAlert,
  CircleCheck,
  Download,
  ExternalLink,
  LoaderCircle,
  Play,
  Volume2,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { applyFastVoice, getFastVoiceStatus, openExternal, prepareFastVoice, speakText } from '../api'
import type { FastVoiceStatus, VoiceStatus } from '../types'
import { playVoiceAudio } from '../voice'
import { Button } from './ui/button'

const STATE_LABELS: Record<FastVoiceStatus['state'], string> = {
  unsupported: 'Not for this computer',
  missing: 'Not downloaded',
  downloading: 'Downloading',
  ready: 'Ready',
  failed: 'Failed',
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected error.'
}

const megabytes = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`

/** The voice that reads answers: on this computer, in tens of milliseconds. */
export function FastVoiceCard({ onApplied }: { onApplied?: (status: VoiceStatus) => void }) {
  const [status, setStatus] = useState<FastVoiceStatus | null>(null)
  const [busy, setBusy] = useState<'download' | 'apply' | 'try' | null>(null)
  const [error, setError] = useState<string | null>(null)

  const reload = useCallback(async () => {
    try {
      setStatus(await getFastVoiceStatus())
    } catch (reason) {
      setError(errorMessage(reason))
    }
  }, [])

  useEffect(() => {
    void reload()
  }, [reload])

  const isDownloading = status?.state === 'downloading' || busy === 'download'
  useEffect(() => {
    if (!isDownloading) return
    const timer = window.setInterval(() => void reload(), 1_000)
    return () => window.clearInterval(timer)
  }, [isDownloading, reload])

  const run = async (kind: 'download' | 'apply' | 'try', work: () => Promise<void>) => {
    setBusy(kind)
    setError(null)
    try {
      await work()
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
      void reload()
    }
  }

  const use = async (on: boolean) => {
    onApplied?.(await applyFastVoice(on))
  }
  const download = () =>
    run('download', async () => {
      await prepareFastVoice()
      // Downloading it is asking for it.
      await use(true)
    })
  const listen = () =>
    run('try', async () => {
      const audio = await speakText({
        text: status?.active ? 'Hej! Så här låter jag.' : 'Hello! This is how I sound.',
        consentRemote: false,
      })
      await playVoiceAudio(audio)
    })

  const state = status?.state ?? 'missing'
  const percent = status?.totalBytes
    ? Math.min(100, Math.round((status.bytesDownloaded / status.totalBytes) * 100))
    : 0

  return (
    <div className="omni-model" aria-label="Fast voice">
      <div className="omni-model-block">
        <div className="omni-model-block-head">
          <span className="omni-model-icon" aria-hidden="true">
            <Volume2 size={15} />
          </span>
          <div>
            <h3 className="omni-model-title">Fast voice{status ? ` · ${status.name}` : ''}</h3>
            <p className="omni-model-subtitle">
              Reads answers in Swedish and English, with no wait and no graphics card
            </p>
          </div>
        </div>
        <div className="search-model-state">
          <span className={`search-model-badge is-${state}`} data-state={state}>
            {state === 'ready' ? (
              <CircleCheck size={14} aria-hidden="true" />
            ) : state === 'downloading' ? (
              <LoaderCircle size={14} aria-hidden="true" className="index-spin" />
            ) : (
              <Download size={14} aria-hidden="true" />
            )}
            {STATE_LABELS[state]}
          </span>
          {status && !status.builtIn ? (
            <span className="search-model-loaded">{megabytes(status.totalBytes)}</span>
          ) : null}
          {status?.active ? (
            <span className="search-model-badge is-ready" data-state="active">
              <CircleCheck size={14} aria-hidden="true" />
              In use for answers
            </span>
          ) : null}
        </div>
        {state === 'downloading' ? (
          <div className="search-model-progress" aria-live="polite">
            <div
              className="search-progress"
              role="progressbar"
              aria-label="Fast voice download progress"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent}
            >
              <span style={{ width: `${percent}%` }} />
            </div>
            <span>{percent}%</span>
          </div>
        ) : null}
        <div className="omni-model-actions">
          {state === 'missing' || state === 'failed' ? (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void download()}
              disabled={busy !== null}
            >
              <Download size={14} aria-hidden="true" />
              {busy === 'download' ? 'Downloading…' : 'Download the fast voice'}
            </Button>
          ) : null}
          {state === 'ready' ? (
            <>
              <Button
                variant={status?.active ? 'outline' : 'secondary'}
                size="sm"
                onClick={() => void run('apply', () => use(!status?.active))}
                disabled={busy !== null}
              >
                <Volume2 size={14} aria-hidden="true" />
                {status?.active ? 'Use the speech endpoint instead' : 'Use the fast voice'}
              </Button>
              {status?.active ? (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => void listen()}
                  disabled={busy !== null}
                >
                  <Play size={14} aria-hidden="true" />
                  Listen
                </Button>
              ) : null}
            </>
          ) : null}
          {status && !status.builtIn ? (
            <Button variant="ghost" size="sm" onClick={() => void openExternal(status.pageUrl)}>
              <ExternalLink size={14} aria-hidden="true" />
              Project page
            </Button>
          ) : null}
        </div>
        {status && !status.builtIn ? (
          <div className="search-model-attribution">
            <p>{status.license}</p>
          </div>
        ) : null}
        {error || (state === 'failed' && status?.error) ? (
          <p className="search-banner is-error" role="alert">
            <CircleAlert size={15} aria-hidden="true" />
            {error ?? status?.error}
          </p>
        ) : null}
      </div>
    </div>
  )
}
