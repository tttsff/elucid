import { Dialog } from '@base-ui/react/dialog'
import { X } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { useDialogFocusReturn } from '../focusReturn'
import { previewStoryTest, saveStoryTest } from './api'
import type { StoryTestKind, StoryTestPreview, StoryTestRunner } from './types'
import './storyTest.css'

export type StoryTestDialogProps = {
  open: boolean
  actionId: string | null
  actionLabel: string | null
  onOpenChange: (open: boolean) => void
  onOpenFile: (path: string, language: string | null) => void
}

function DiffView({ diff }: { diff: string }) {
  const lines = diff.split('\n')
  return (
    <pre className="agent-diff" aria-label="Test draft diff">
      {lines.map((line, index) => {
        const className =
          line.startsWith('@@')
            ? 'is-hunk'
            : line.startsWith('+') && !line.startsWith('+++')
              ? 'is-add'
              : line.startsWith('-') && !line.startsWith('---')
                ? 'is-remove'
                : undefined
        return (
          <span key={`${index}-${line.slice(0, 12)}`} className={className}>
            {line}
            {index < lines.length - 1 ? '\n' : null}
          </span>
        )
      })}
    </pre>
  )
}

export function StoryTestDialog({
  open,
  actionId,
  actionLabel,
  onOpenChange,
  onOpenFile,
}: StoryTestDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [kind, setKind] = useState<StoryTestKind>('browser')
  const [runner, setRunner] = useState<StoryTestRunner | null>(null)
  const [includeEarlier, setIncludeEarlier] = useState(true)
  const [requestStepId, setRequestStepId] = useState<string | null>(null)
  const [values, setValues] = useState<Record<string, string>>({})
  const [preview, setPreview] = useState<StoryTestPreview | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    if (!open || !actionId) return
    let cancelled = false
    setBusy(true)
    setError(null)
    previewStoryTest({
      actionId,
      kind,
      runner,
      includeEarlier,
      values,
      requestStepId,
    })
      .then((next) => {
        if (!cancelled) setPreview(next)
      })
      .catch((reason: unknown) => {
        if (!cancelled) {
          setPreview(null)
          setError(typeof reason === 'string' ? reason : 'The test draft could not be created.')
        }
      })
      .finally(() => {
        if (!cancelled) setBusy(false)
      })
    return () => {
      cancelled = true
    }
  }, [open, actionId, kind, runner, includeEarlier, values, requestStepId])

  async function save() {
    if (!preview) return
    setBusy(true)
    setError(null)
    try {
      const saved = await saveStoryTest(preview.suggestedPath, preview.content)
      onOpenFile(saved.path, preview.language)
      onOpenChange(false)
    } catch (reason: unknown) {
      setError(typeof reason === 'string' ? reason : 'The test could not be saved.')
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog story-test-dialog"
          aria-label="Create test from Story"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">Create test from Story</Dialog.Title>
              <Dialog.Description className="keymap-description">
                {actionLabel
                  ? `Draft a test from ${actionLabel}. Nothing is written until you save.`
                  : 'Draft a test from the selected Story. Nothing is written until you save.'}
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close create test">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="data-scroll story-test-body">
            <div className="story-test-controls">
              <label>
                Test kind
                <select
                  value={kind}
                  onChange={(event) => setKind(event.target.value as StoryTestKind)}
                >
                  <option value="browser">Browser test</option>
                  <option value="api">API test</option>
                </select>
              </label>
              {kind === 'browser' ? (
                <label className="story-test-check">
                  <input
                    type="checkbox"
                    checked={includeEarlier}
                    onChange={(event) => setIncludeEarlier(event.target.checked)}
                  />
                  Include earlier actions on this page
                  {preview ? ` (${preview.earlierCount})` : ''}
                </label>
              ) : null}
              {kind === 'api' && preview && preview.runners.length > 0 ? (
                <label>
                  Runner
                  <select
                    value={runner ?? preview.runner ?? preview.runners[0]?.id}
                    onChange={(event) => setRunner(event.target.value as StoryTestRunner)}
                  >
                    {preview.runners.map((choice) => (
                      <option key={choice.id} value={choice.id}>
                        {choice.label}
                      </option>
                    ))}
                  </select>
                </label>
              ) : null}
              {kind === 'api' && preview && preview.requests.length > 1 ? (
                <label>
                  Request
                  <select
                    value={requestStepId ?? preview.requests[0]?.stepId}
                    onChange={(event) => setRequestStepId(event.target.value)}
                  >
                    {preview.requests.map((choice) => (
                      <option key={choice.stepId} value={choice.stepId}>
                        {choice.label}
                      </option>
                    ))}
                  </select>
                </label>
              ) : null}
            </div>
            {preview?.placeholders
              .filter((placeholder) => !placeholder.confidential)
              .map((placeholder) => (
                <label key={placeholder.id} className="story-test-value">
                  {placeholder.label}
                  <Input
                    value={values[placeholder.id] ?? ''}
                    placeholder="Not recorded"
                    autoComplete="off"
                    onChange={(event) =>
                      setValues((current) => ({
                        ...current,
                        [placeholder.id]: event.target.value,
                      }))
                    }
                  />
                </label>
              ))}
            {preview?.placeholders
              .filter((placeholder) => placeholder.confidential)
              .map((placeholder) => (
                <p key={placeholder.id} className="story-test-note">
                  {placeholder.label} is confidential. The test reads{' '}
                  {placeholder.envVar ?? 'an environment variable'} and does not store the value.
                </p>
              ))}
            {preview?.notes.map((note) => (
              <p key={note} className="story-test-note">
                {note}
              </p>
            ))}
            {preview ? (
              <div className="agent-diff-frame">
                <p className="agent-diff-label">
                  New file {preview.suggestedPath}
                  {preview.pathTaken ? ' (the first name is already used)' : ''}
                </p>
                <DiffView diff={preview.diff} />
              </div>
            ) : null}
            {error ? (
              <p className="story-test-error" role="alert">
                {error}
              </p>
            ) : null}
            <div className="story-test-actions">
              <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
                Cancel
              </Button>
              <Button type="button" disabled={!preview || busy} onClick={() => void save()}>
                Save test
              </Button>
            </div>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
