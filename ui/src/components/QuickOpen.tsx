import { Dialog } from '@base-ui/react/dialog'
import {
  CircleAlert,
  CornerDownLeft,
  FileCode2,
  LoaderCircle,
  Search,
  X,
} from 'lucide-react'
import { useEffect, useId, useMemo, useState } from 'react'
import { getIndexReport } from '../api'
import { editableProjectFiles } from '../fileTree'
import { useDialogFocusReturn } from '../focusReturn'
import type { IndexReport, ProjectFileInfo } from '../types'
import { isImeKey } from '../imeComposition'

export type QuickOpenProps = {
  projectOpen: boolean
  indexRevision: number | null
  onClose: () => void
  onOpenFile: (path: string, language: string | null) => void
}

const MAX_RESULTS = 60

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The project index is unavailable.'
}

function fuzzyScore(path: string, query: string): number | null {
  if (!query) return 0
  const lower = path.toLowerCase()
  const tokens = query.split(/\s+/).filter(Boolean)
  if (tokens.length === 0) return 0
  let score = 0
  for (const token of tokens) {
    const direct = lower.indexOf(token)
    if (direct >= 0) {
      score += 100 + (lower.endsWith(token) ? 30 : 0)
      if (direct === 0) score += 10
      continue
    }
    let cursor = 0
    let consecutive = 0
    let tokenScore = 0
    for (const character of token) {
      const found = lower.indexOf(character, cursor)
      if (found === -1) return null
      consecutive = found === cursor ? consecutive + 1 : 0
      tokenScore += 1 + consecutive * 4
      cursor = found + 1
    }
    score += tokenScore
  }
  return score - lower.length * 0.01 - (lower.split('/').length - 1) * 0.5
}

function rankFiles(files: ProjectFileInfo[], query: string): ProjectFileInfo[] {
  const normalized = query.trim().toLowerCase()
  const scored = files
    .map((file) => ({ file, score: fuzzyScore(file.relativePath, normalized) }))
    .filter((entry): entry is { file: ProjectFileInfo; score: number } => entry.score !== null)
  scored.sort((left, right) => {
    if (normalized && left.score !== right.score) return right.score - left.score
    return left.file.relativePath.localeCompare(right.file.relativePath)
  })
  return scored.map((entry) => entry.file)
}

function splitPath(path: string): { name: string; directory: string } {
  const index = path.lastIndexOf('/')
  if (index === -1) return { name: path, directory: 'project root' }
  return { name: path.slice(index + 1), directory: path.slice(0, index) }
}

export function QuickOpen({
  projectOpen,
  indexRevision,
  onClose,
  onOpenFile,
}: QuickOpenProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const listId = useId()
  const [query, setQuery] = useState('')
  const [activeIndex, setActiveIndex] = useState(0)
  const [report, setReport] = useState<IndexReport | null>(null)
  const [loading, setLoading] = useState(projectOpen)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!projectOpen) return
    let cancelled = false
    void getIndexReport()
      .then((next) => {
        if (cancelled) return
        setReport(next)
        setLoading(false)
        setError(null)
      })
      .catch((reason: unknown) => {
        if (cancelled) return
        setLoading(false)
        setError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [projectOpen, indexRevision])

  const files = useMemo(
    () => (report ? editableProjectFiles(report.files) : []),
    [report],
  )
  const results = useMemo(
    () => rankFiles(files, query).slice(0, MAX_RESULTS),
    [files, query],
  )
  const active = Math.min(activeIndex, Math.max(0, results.length - 1))
  const activeFile = results[active]

  function run(file: ProjectFileInfo) {
    onOpenFile(file.relativePath, file.language)
    onClose()
  }

  return (
    <Dialog.Root
      open
      onOpenChange={(next) => {
        if (!next) onClose()
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="palette-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette quick-open"
          aria-label="Quick open files"
        >
          <div className="palette-input-row">
            <Search size={15} aria-hidden="true" />
            <input
              autoFocus
              value={query}
              onChange={(event) => {
                setQuery(event.target.value)
                setActiveIndex(0)
              }}
              onKeyDown={(event) => {
                if (isImeKey(event)) return
                if (event.key === 'ArrowDown') {
                  event.preventDefault()
                  setActiveIndex((current) =>
                    Math.min(current + 1, Math.max(0, results.length - 1)),
                  )
                } else if (event.key === 'ArrowUp') {
                  event.preventDefault()
                  setActiveIndex((current) => Math.max(current - 1, 0))
                } else if (event.key === 'Enter') {
                  event.preventDefault()
                  if (activeFile) run(activeFile)
                } else if (event.key === 'Escape') {
                  event.preventDefault()
                  onClose()
                }
              }}
              placeholder="Type a file name…"
              aria-label="File search"
              aria-controls={listId}
              aria-activedescendant={
                activeFile ? `${listId}-file-${active}` : undefined
              }
            />
            <kbd aria-hidden="true">Esc</kbd>
            <Dialog.Close className="palette-close" aria-label="Close quick open">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </div>
          <ul className="palette-list" id={listId} role="listbox" aria-label="Files">
            {!projectOpen ? (
              <li className="palette-empty">Open a project to use Quick Open.</li>
            ) : loading ? (
              <li className="palette-empty">
                <span className="quick-open-state">
                  <LoaderCircle className="spin" size={14} aria-hidden="true" />
                  Reading the project index…
                </span>
              </li>
            ) : error ? (
              <li className="palette-empty">
                <span className="quick-open-state quick-open-state-error" role="alert">
                  <CircleAlert size={14} aria-hidden="true" />
                  {error}
                </span>
              </li>
            ) : files.length === 0 ? (
              <li className="palette-empty">No editable files in this project.</li>
            ) : results.length === 0 ? (
              <li className="palette-empty">No files match “{query.trim()}”.</li>
            ) : (
              results.map((file, index) => {
                const { name, directory } = splitPath(file.relativePath)
                return (
                  <li key={file.relativePath} role="presentation">
                    <button
                      type="button"
                      id={`${listId}-file-${index}`}
                      role="option"
                      aria-selected={index === active}
                      tabIndex={-1}
                      className={`palette-row quick-open-row${index === active ? ' is-active' : ''}`}
                      onMouseEnter={() => setActiveIndex(index)}
                      onClick={() => run(file)}
                    >
                      <span className="quick-open-file">
                        <FileCode2 size={14} aria-hidden="true" />
                        <span className="palette-command">
                          <span>{name}</span>
                          <span className="palette-detail">{directory}</span>
                        </span>
                      </span>
                      {file.language ? <kbd>{file.language}</kbd> : null}
                    </button>
                  </li>
                )
              })
            )}
          </ul>
          <footer className="palette-footer">
            <span>
              <CornerDownLeft size={11} aria-hidden="true" /> open
            </span>
            <span>↑↓ move</span>
            <span className="palette-provider">
              {files.length === 0
                ? '0 files'
                : results.length === files.length
                  ? `${files.length} files`
                  : `${results.length} of ${files.length} files`}
            </span>
          </footer>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
