import {
  CircleAlert,
  GitBranch,
  RefreshCw,
  ShieldCheck,
  SquareArrowOutUpRight,
} from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { gitChangeLabel, parseGitStatus, type GitStatusSummary } from './gitChanges'
import {
  gitDiff,
  gitStatus,
  gitTrustGrant,
  gitTrustPreview,
  gitTrustRevoke,
} from '../api'
import { Button } from './ui/button'

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'Git reported an unexpected error.'
}

function isTrustError(message: string): boolean {
  return /not trusted|trust/i.test(message)
}

function friendlyGitError(message: string): string {
  if (/top-level mismatch/i.test(message)) {
    return 'This project folder sits inside a larger Git repository. Open the repository root to see its changes.'
  }
  if (/not a git repository/i.test(message)) {
    return 'No Git repository was found at this project root.'
  }
  return message
}

const MAX_DIFF_LINES = 500

function diffLineClass(line: string): string {
  if (line.startsWith('+++') || line.startsWith('---')) return ' is-meta'
  if (line.startsWith('@@')) return ' is-hunk'
  if (line.startsWith('+')) return ' is-add'
  if (line.startsWith('-')) return ' is-del'
  if (line.startsWith('diff --git') || line.startsWith('index ')) return ' is-meta'
  return ''
}

/** Read-only Git status and diff for the current project. */
export function GitChangesView({
  active,
  activePath = null,
  refreshKey = null,
}: {
  active: boolean
  activePath?: string | null
  refreshKey?: number | null
}) {
  const [summary, setSummary] = useState<GitStatusSummary | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [needsTrust, setNeedsTrust] = useState(false)
  const [granting, setGranting] = useState(false)
  const [selectedPath, setSelectedPath] = useState<string | null>(null)
  const [diff, setDiff] = useState<string | null>(null)
  const [diffLoading, setDiffLoading] = useState(false)
  const [diffError, setDiffError] = useState<string | null>(null)
  const requestRef = useRef(0)

  const load = useCallback(async () => {
    const request = ++requestRef.current
    setLoading(true)
    setError(null)
    try {
      const output = await gitStatus()
      if (request !== requestRef.current) return
      if (output.code !== 0) {
        const message = output.stderr.trim() || 'Git status failed.'
        if (isTrustError(message)) setNeedsTrust(true)
        else setError(friendlyGitError(message))
        setSummary(null)
        return
      }
      setSummary(parseGitStatus(output.stdout))
      setNeedsTrust(false)
    } catch (cause) {
      if (request !== requestRef.current) return
      const message = errorMessage(cause)
      if (isTrustError(message)) {
        setNeedsTrust(true)
        setError(null)
      } else {
        setError(friendlyGitError(message))
      }
    } finally {
      if (request === requestRef.current) setLoading(false)
    }
  }, [])

  useEffect(() => {
    if (!active) return
    void load()
  }, [active, load, refreshKey])

  useEffect(() => {
    if (!selectedPath) {
      setDiff(null)
      setDiffError(null)
      return
    }
    let cancelled = false
    setDiffLoading(true)
    setDiffError(null)
    void gitDiff(selectedPath, false)
      .then((output) => {
        if (cancelled) return
        if (output.code !== 0) {
          setDiff(null)
          setDiffError(output.stderr.trim() || 'Git diff failed.')
        } else {
          setDiff(output.stdout)
        }
      })
      .catch((cause) => {
        if (!cancelled) {
          setDiff(null)
          setDiffError(errorMessage(cause))
        }
      })
      .finally(() => {
        if (!cancelled) setDiffLoading(false)
      })
    return () => {
      cancelled = true
    }
  }, [selectedPath, refreshKey])

  async function grantTrust() {
    if (granting) return
    setGranting(true)
    setError(null)
    try {
      const preview = await gitTrustPreview()
      await gitTrustGrant(preview)
      setNeedsTrust(false)
      await load()
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setGranting(false)
    }
  }

  async function revokeTrust() {
    try {
      await gitTrustRevoke()
    } catch (cause) {
      setError(errorMessage(cause))
      return
    }
    setSummary(null)
    setSelectedPath(null)
    setNeedsTrust(true)
  }

  const changes = summary?.changes ?? []
  const diffLines = diff ? diff.split('\n') : []

  return (
    <section className="git-changes" aria-label="Git changes">
      <header className="git-changes-head">
        <span className="git-changes-count" aria-live="polite">
          {loading ? 'Reading…' : `${changes.length} changed`}
        </span>
        <button
          type="button"
          className="editor-icon-button"
          aria-label="Refresh git status"
          title="Refresh git status"
          disabled={loading || needsTrust}
          onClick={() => {
            setSelectedPath(null)
            void load()
          }}
        >
          <RefreshCw size={13} aria-hidden="true" />
        </button>
      </header>

      {summary?.branch ? (
        <p className="git-changes-branch" title={summary.branch}>
          <GitBranch size={12} aria-hidden="true" />
          <span>{summary.branch}</span>
        </p>
      ) : null}

      {needsTrust ? (
        <div className="git-trust-card" role="status">
          <span className="git-trust-icon" aria-hidden="true">
            <ShieldCheck size={16} />
          </span>
          <p className="git-trust-title">Read-only Git is off for this project</p>
          <p className="git-trust-copy">
            Elucid runs only fixed read-only commands (status and diff) with
            project hooks disabled. Repository config and content filters can
            still execute with your account, so access is opt-in per project.
          </p>
          <Button
            type="button"
            size="sm"
            disabled={granting}
            onClick={() => void grantTrust()}
          >
            {granting ? 'Granting…' : 'Allow read-only Git'}
          </Button>
        </div>
      ) : null}

      {error ? (
        <div className="git-changes-error" role="alert">
          <CircleAlert size={14} aria-hidden="true" />
          <span>{error}</span>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void load()}
          >
            Retry
          </Button>
        </div>
      ) : null}

      {!needsTrust && !error && summary && changes.length === 0 ? (
        <p className="git-changes-empty" role="status">
          No local changes in this repository.
        </p>
      ) : null}

      {!needsTrust && changes.length > 0 ? (
        <ul className="git-change-list" aria-label="Changed files">
          {changes.map((change) => {
            const selected = change.path === selectedPath
            const isActive = activePath === change.path
            return (
              <li key={`${change.path}-${change.index}${change.worktree}`}>
                <button
                  type="button"
                  className={`git-change-item${selected ? ' is-selected' : ''}${
                    isActive ? ' is-current' : ''
                  }`}
                  aria-pressed={selected}
                  title={change.originalPath ? `${change.originalPath} → ${change.path}` : change.path}
                  onClick={() =>
                    setSelectedPath(selected ? null : change.path)
                  }
                >
                  <span
                    className={`git-change-badge is-${change.kind}`}
                    aria-label={change.kind}
                  >
                    {gitChangeLabel(change)}
                  </span>
                  <span className="git-change-path">
                    {change.originalPath ? (
                      <span className="git-change-original">
                        {change.originalPath} →{' '}
                      </span>
                    ) : null}
                    {change.path}
                  </span>
                </button>
                {selected ? (
                  <div className="git-change-diff" role="region" aria-label={`Diff for ${change.path}`}>
                    {diffLoading ? (
                      <p className="git-change-note" role="status">
                        Loading diff…
                      </p>
                    ) : diffError ? (
                      <p className="git-change-note is-error" role="alert">
                        {diffError}
                      </p>
                    ) : diff && diff.trim().length > 0 ? (
                      <>
                        <pre className="git-diff-pre">
                          {diffLines.slice(0, MAX_DIFF_LINES).map((line, lineIndex) => (
                            <span
                              key={lineIndex}
                              className={`git-diff-line${diffLineClass(line)}`}
                            >
                              {line || ' '}
                              {'\n'}
                            </span>
                          ))}
                        </pre>
                        {diffLines.length > MAX_DIFF_LINES ? (
                          <p className="git-change-note">
                            Showing the first {MAX_DIFF_LINES} of {diffLines.length} lines.
                          </p>
                        ) : null}
                      </>
                    ) : (
                      <p className="git-change-note">
                        No unstaged diff for this file (it may be staged or
                        untracked).
                      </p>
                    )}
                  </div>
                ) : null}
              </li>
            )
          })}
        </ul>
      ) : null}

      {summary && !needsTrust ? (
        <button
          type="button"
          className="git-changes-revoke"
          title="Revoke read-only Git access for this project"
          onClick={() => void revokeTrust()}
        >
          <SquareArrowOutUpRight size={11} aria-hidden="true" />
          Revoke Git access
        </button>
      ) : null}
    </section>
  )
}
