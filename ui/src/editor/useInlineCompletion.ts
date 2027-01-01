import { useCallback, useEffect, useRef, useState } from 'react'
import {
  cancelCodeCompletion,
  codeComplete,
  getCodeCompletionStatus,
} from '../api'
import {
  INLINE_COMPLETION_DELAY_MS,
  completionContext,
  isSecretCompletionPath,
  shouldRequestCompletion,
} from './inlineCompletion'
import type { InlineSuggestion } from './inlineCompletion'

export type InlineCompletionEdit = {
  path: string
  language: string | null
  doc: string
  head: number
}

type Options = {
  enabled: boolean
  /** True while the language-server completion list is open. */
  lspCompletionOpen: boolean
}

/**
 * Ask the local model for an inline suggestion after a pause in typing.
 * Requests never block the editor: a newer edit cancels the pending request,
 * and answers for older text are dropped.
 */
export function useInlineCompletion({ enabled, lspCompletionOpen }: Options) {
  const [suggestion, setSuggestion] = useState<
    (InlineSuggestion & { path: string }) | null
  >(null)
  const [notice, setNotice] = useState<string | null>(null)
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const sequenceRef = useRef(0)
  const checkedRef = useRef(false)
  const lspOpenRef = useRef(lspCompletionOpen)
  lspOpenRef.current = lspCompletionOpen

  const inFlightRef = useRef(false)
  const cancelPending = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current)
      timerRef.current = null
    }
    sequenceRef.current += 1
    // Only tell the backend when a model request is actually running, so
    // ordinary typing costs no extra round trip.
    if (inFlightRef.current) {
      inFlightRef.current = false
      void cancelCodeCompletion().catch(() => undefined)
    }
  }, [])

  const dismiss = useCallback(() => {
    cancelPending()
    setSuggestion(null)
  }, [cancelPending])

  // When the setting is switched on, check once that a suitable local model
  // is available and explain what is missing otherwise.
  useEffect(() => {
    if (!enabled) {
      checkedRef.current = false
      setNotice(null)
      dismiss()
      return
    }
    if (checkedRef.current) return
    checkedRef.current = true
    let cancelled = false
    getCodeCompletionStatus()
      .then((status) => {
        if (cancelled) return
        setNotice(status.available ? null : (status.message ?? null))
      })
      .catch(() => {
        if (!cancelled) {
          setNotice(
            'Inline suggestions need the Elucid desktop app and a local model server.',
          )
        }
      })
    return () => {
      cancelled = true
    }
  }, [enabled, dismiss])

  useEffect(() => () => cancelPending(), [cancelPending])

  const onEdit = useCallback(
    (edit: InlineCompletionEdit) => {
      cancelPending()
      setSuggestion(null)
      if (
        !enabled ||
        lspOpenRef.current ||
        isSecretCompletionPath(edit.path) ||
        !shouldRequestCompletion(edit.doc, edit.head)
      ) {
        return
      }
      const sequence = sequenceRef.current
      timerRef.current = setTimeout(() => {
        timerRef.current = null
        const { prefix, suffix } = completionContext(edit.doc, edit.head)
        inFlightRef.current = true
        codeComplete(sequence, {
          path: edit.path,
          prefix,
          suffix,
          language: edit.language,
        })
          .then((view) => {
            if (sequence !== sequenceRef.current) return
            inFlightRef.current = false
            if (view.cancelled) return
            if (view.unavailable) {
              setNotice(view.unavailable)
              return
            }
            setNotice(null)
            if (!view.text || lspOpenRef.current) return
            setSuggestion({
              path: edit.path,
              from: edit.head,
              text: view.text,
              doc: edit.doc,
            })
          })
          .catch(() => {
            if (sequence === sequenceRef.current) inFlightRef.current = false
          })
      }, INLINE_COMPLETION_DELAY_MS)
    },
    [cancelPending, enabled],
  )

  return {
    suggestion,
    notice: enabled ? notice : null,
    onEdit,
    dismiss,
    dismissNotice: useCallback(() => setNotice(null), []),
  }
}
