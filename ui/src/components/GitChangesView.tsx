import {
  CircleAlert,
  GitBranch,
  Minus,
  Plus,
  RefreshCw,
  ShieldCheck,
  SquareArrowOutUpRight,
} from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { gitChangeLabel, parseGitStatus, type GitChange, type GitStatusSummary } from './gitChanges'
import { parseGitDiffHunks } from './gitDiffHunks'
import {
  gitApplyHunk,
  gitCommit,
  gitDiff,
  gitStage,
  gitStatus,
  gitTrustGrant,
  gitTrustPreview,
  gitTrustRevoke,
  gitUnstage,
  gitWriteGrant,
  gitWriteState,
} from '../api'
import type { GitWriteState } from '../types'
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
  return message.replace(/^workspace failed: /, '')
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

type Selection = { path: string; staged: boolean }

type WriteView =
  | { kind: 'loading' }
  | { kind: 'unavailable' }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; state: GitWriteState }

function changePaths(change: GitChange): string[] {
  return change.originalPath ? [change.path, change.originalPath] : [change.path]
}

function isStaged(change: GitChange): boolean {
  return change.kind !== 'untracked' && change.kind !== 'unmerged' && change.index !== '.'
}

function isUnstaged(change: GitChange): boolean {
  return change.kind === 'untracked' || (change.kind !== 'unmerged' && change.worktree !== '.')
}

function FileList({
  label,
  changes,
  selection,
  staged,
  activePath,
  action,
  onSelect,
}: {
  label: string
  changes: GitChange[]
  selection: Selection | null
  staged: boolean
  activePath: string | null
  /** Stage or unstage one file; omitted while writing is off. */
  action: ((change: GitChange) => void) | null
  onSelect: (selection: Selection) => void
}) {
  return (
    <ul className="git-change-list" aria-label={label}>
      {changes.map((change) => {
        const selected = selection?.path === change.path && selection.staged === staged
        const isActive = activePath === change.path
        const verb = staged ? 'Unstage' : 'Stage'
        return (
          <li key={`${change.path}-${change.index}${change.worktree}`}>
            <div className="git-change-row">
              <button
                type="button"
                className={`git-change-item${selected ? ' is-selected' : ''}${
                  isActive ? ' is-current' : ''
                }`}
                aria-pressed={selected}
                title={change.originalPath ? `${change.originalPath} → ${change.path}` : change.path}
                onClick={() => onSelect({ path: change.path, staged })}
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
              {action ? (
                <button
                  type="button"
                  className="editor-icon-button git-change-action"
                  aria-label={`${verb} ${change.path}`}
                  title={`${verb} ${change.path}`}
                  onClick={() => action(change)}
                >
                  {staged ? <Minus size={13} aria-hidden="true" /> : <Plus size={13} aria-hidden="true" />}
                </button>
              ) : null}
            </div>
          </li>
        )
      })}
    </ul>
  )
}

/** Git status, diffs, staging and commits for the current project. */
export function GitChangesView({
  active,
  activePath = null,
  refreshKey = null,
  onCommitted,
}: {
  active: boolean
  activePath?: string | null
  refreshKey?: number | null
  /** Called after a commit so the editor can refresh its gutter marks. */
  onCommitted?: () => void
}) {
  const [summary, setSummary] = useState<GitStatusSummary | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [needsTrust, setNeedsTrust] = useState(false)
  const [granting, setGranting] = useState(false)
  const [selection, setSelection] = useState<Selection | null>(null)
  const [diff, setDiff] = useState<string | null>(null)
  const [diffLoading, setDiffLoading] = useState(false)
  const [diffError, setDiffError] = useState<string | null>(null)
  const [write, setWrite] = useState<WriteView>({ kind: 'loading' })
  const [busy, setBusy] = useState(false)
  const [writeError, setWriteError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [message, setMessage] = useState('')
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [revision, setRevision] = useState(0)
  const requestRef = useRef(0)
  const busyRef = useRef(false)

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
    try {
      const state = await gitWriteState()
      if (request === requestRef.current) setWrite({ kind: 'ready', state })
    } catch (cause) {
      if (request !== requestRef.current) return
      // Older backends have no write commands; the view then stays read-only.
      const text = errorMessage(cause)
      setWrite(
        /not found|unknown command/i.test(text)
          ? { kind: 'unavailable' }
          : { kind: 'error', message: friendlyGitError(text) },
      )
    }
  }, [])

  useEffect(() => {
    if (!active) return
    void load()
  }, [active, load, refreshKey, revision])

  useEffect(() => {
    if (!selection) {
      setDiff(null)
      setDiffError(null)
      return
    }
    let cancelled = false
    setDiffLoading(true)
    setDiffError(null)
    void gitDiff(selection.path, selection.staged)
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
  }, [selection, refreshKey, revision])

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
    setSelection(null)
    setWrite({ kind: 'loading' })
    setNeedsTrust(true)
  }

  /** Run one write, then reload. A failure never discards the typed message. */
  async function run(action: (token: string) => Promise<void>, done?: string) {
    if (busyRef.current || write.kind !== 'ready') return
    busyRef.current = true
    setBusy(true)
    setWriteError(null)
    setNotice(null)
    try {
      await action(write.state.token)
      if (done) setNotice(done)
    } catch (cause) {
      setWriteError(friendlyGitError(errorMessage(cause)))
    } finally {
      await load()
      // Staging changes the diffs, not only the file list.
      setRevision((value) => value + 1)
      busyRef.current = false
      setBusy(false)
    }
  }

  async function allowWriting() {
    if (busyRef.current) return
    busyRef.current = true
    setBusy(true)
    setWriteError(null)
    try {
      await gitWriteGrant()
    } catch (cause) {
      setWriteError(friendlyGitError(errorMessage(cause)))
    } finally {
      await load()
      // Staging changes the diffs, not only the file list.
      setRevision((value) => value + 1)
      busyRef.current = false
      setBusy(false)
    }
  }

  async function commit(state: GitWriteState) {
    await run(async (token) => {
      const result = await gitCommit(token, message, {
        name: state.identity.name ?? name.trim(),
        email: state.identity.email ?? email.trim(),
      })
      setMessage('')
      setNotice(
        `Committed ${result.oid.slice(0, 7)} on ${result.branch ?? 'a detached HEAD'}.`,
      )
      onCommitted?.()
    })
  }

  const changes = summary?.changes ?? []
  const state = write.kind === 'ready' && write.state.allowed ? write.state : null
  const conflicts = changes.filter((change) => change.kind === 'unmerged')
  const stagedChanges = changes.filter(isStaged)
  const unstagedChanges = changes.filter(isUnstaged)
  // Submodule pointers are left out of the read-only status but are committed.
  const listed = new Set(changes.map((change) => change.path))
  const stagedOnly = (state?.staged ?? []).filter((entry) => !listed.has(entry.path))
  const stagedCount = (state?.staged.length ?? stagedChanges.length) || 0
  const missingIdentity = state !== null && (!state.identity.name || !state.identity.email)
  const canCommit =
    state !== null &&
    !busy &&
    state.staged.length > 0 &&
    state.conflicts === 0 &&
    state.operation === null &&
    message.trim().length > 0 &&
    (!missingIdentity || (name.trim().length > 0 && email.trim().length > 0))
  const parsed = diff ? parseGitDiffHunks(diff) : null
  const diffLines = diff ? diff.split('\n') : []
  const hunksUsable =
    state !== null &&
    selection !== null &&
    parsed !== null &&
    parsed.wholeFileOnly === null &&
    parsed.hunks.length > 0 &&
    diffLines.length <= MAX_DIFF_LINES
  const refresh = () => setRevision((value) => value + 1)

  const diffView = (forSelection: Selection) =>
    selection?.path === forSelection.path && selection.staged === forSelection.staged ? (
      <div className="git-change-diff" role="region" aria-label={`Diff for ${forSelection.path}`}>
        {diffLoading ? (
          <p className="git-change-note" role="status">
            Loading diff…
          </p>
        ) : diffError ? (
          <p className="git-change-note is-error" role="alert">
            {diffError}
          </p>
        ) : diff && diff.trim().length > 0 && parsed ? (
          <>
            {hunksUsable ? (
              parsed.hunks.map((hunk, index) => (
                <div className="git-diff-hunk" key={`${hunk.header}-${index}`}>
                  <div className="git-diff-hunk-head">
                    <span>{hunk.header}</span>
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      disabled={busy}
                      aria-label={`${forSelection.staged ? 'Unstage' : 'Stage'} hunk ${index + 1} of ${forSelection.path}`}
                      onClick={() =>
                        void run((token) =>
                          gitApplyHunk(token, forSelection.path, hunk.text, forSelection.staged),
                        )
                      }
                    >
                      {forSelection.staged ? 'Unstage hunk' : 'Stage hunk'}
                    </Button>
                  </div>
                  <pre className="git-diff-pre">
                    {hunk.lines.map((line, lineIndex) => (
                      <span key={lineIndex} className={`git-diff-line${diffLineClass(line)}`}>
                        {line || ' '}
                        {'\n'}
                      </span>
                    ))}
                  </pre>
                </div>
              ))
            ) : (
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
                {parsed.wholeFileOnly && state ? (
                  <p className="git-change-note">{parsed.wholeFileOnly}</p>
                ) : null}
              </>
            )}
            {diffLines.length > MAX_DIFF_LINES ? (
              <p className="git-change-note">
                Showing the first {MAX_DIFF_LINES} of {diffLines.length} lines. Stage the
                whole file to include the rest.
              </p>
            ) : null}
          </>
        ) : (
          <p className="git-change-note">
            {forSelection.staged
              ? 'No staged diff for this file.'
              : 'No unstaged diff for this file (it may be untracked).'}
          </p>
        )}
      </div>
    ) : null

  const select = (next: Selection) =>
    setSelection((current) =>
      current?.path === next.path && current.staged === next.staged ? null : next,
    )

  const section = (
    title: string,
    list: GitChange[],
    staged: boolean,
    extra: GitChange[] = [],
    writable = true,
  ) => {
    const all = [...list, ...extra]
    if (all.length === 0) return null
    const action = state && writable
      ? (change: GitChange) =>
          void run((token) =>
            staged
              ? gitUnstage(token, [change.path])
              : gitStage(token, changePaths(change)),
          )
      : null
    return (
      <section className="git-change-section" aria-label={title}>
        <div className="git-change-section-head">
          <span>
            {title} · {all.length}
          </span>
          {state && writable ? (
            <button
              type="button"
              className="git-changes-link"
              disabled={busy}
              onClick={() =>
                void run((token) =>
                  staged
                    ? gitUnstage(token, all.map((change) => change.path))
                    : gitStage(token, all.flatMap(changePaths)),
                )
              }
            >
              {staged ? 'Unstage all' : 'Stage all'}
            </button>
          ) : null}
        </div>
        <FileList
          label={title}
          changes={all}
          selection={selection}
          staged={staged}
          activePath={activePath}
          action={busy ? null : action}
          onSelect={select}
        />
        {selection?.staged === staged &&
        all.some((change) => change.path === selection.path)
          ? diffView(selection)
          : null}
      </section>
    )
  }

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
            setSelection(null)
            refresh()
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

      {!needsTrust && summary && write.kind === 'ready' && !write.state.allowed ? (
        <div className="git-trust-card" role="status">
          <span className="git-trust-icon" aria-hidden="true">
            <ShieldCheck size={16} />
          </span>
          <p className="git-trust-title">Staging and commits are off for this project</p>
          <p className="git-trust-copy">
            Turn them on to stage files or single hunks and commit from this view.
            Elucid runs only fixed Git commands, never pushes, and never runs your
            Git hooks, because hooks can run code from the project. The agent
            cannot stage or commit.
          </p>
          <Button type="button" size="sm" disabled={busy} onClick={() => void allowWriting()}>
            {busy ? 'Turning on…' : 'Allow staging and commits'}
          </Button>
        </div>
      ) : null}

      {write.kind === 'error' && !needsTrust ? (
        <p className="git-change-note is-error" role="alert">
          Staging is unavailable: {write.message}
        </p>
      ) : null}

      {writeError ? (
        <div className="git-changes-error" role="alert">
          <CircleAlert size={14} aria-hidden="true" />
          <span>{writeError}</span>
        </div>
      ) : null}

      {notice ? (
        <p className="git-change-note" role="status">
          {notice}
        </p>
      ) : null}

      {!needsTrust && !error && summary && changes.length === 0 && stagedOnly.length === 0 ? (
        <p className="git-changes-empty" role="status">
          No local changes in this repository.
        </p>
      ) : null}

      {!needsTrust && conflicts.length > 0 ? (
        <>
          <p className="git-change-note">
            Resolve each conflict in the editor, then run <code>git add</code> in a
            terminal. Committing stays blocked until then.
          </p>
          {section('Conflicts', conflicts, false, [], false)}
        </>
      ) : null}

      {!needsTrust
        ? section(
            'Staged changes',
            stagedChanges,
            true,
            stagedOnly.map((entry) => ({
              path: entry.path,
              originalPath: entry.originalPath ?? undefined,
              index: entry.status,
              worktree: '.',
              kind: entry.status === 'A' ? 'added' : 'modified',
            })),
          )
        : null}
      {!needsTrust ? section('Changes', unstagedChanges, false) : null}

      {state && !needsTrust ? (
        <form
          className="git-commit"
          aria-label="Commit staged changes"
          onSubmit={(event) => {
            event.preventDefault()
            if (canCommit) void commit(state)
          }}
        >
          <label className="git-commit-label" htmlFor="git-commit-message">
            Commit message
          </label>
          <textarea
            id="git-commit-message"
            className="git-commit-message"
            rows={3}
            value={message}
            placeholder={`Message for ${stagedCount} staged ${stagedCount === 1 ? 'file' : 'files'}`}
            onChange={(event) => setMessage(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && canCommit) {
                event.preventDefault()
                void commit(state)
              }
            }}
          />
          {missingIdentity ? (
            <fieldset className="git-commit-identity">
              <legend>Git does not know your name and email yet</legend>
              {!state.identity.name ? (
                <input
                  aria-label="Your name"
                  placeholder="Your name"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                />
              ) : null}
              {!state.identity.email ? (
                <input
                  aria-label="Your email"
                  placeholder="Your email"
                  value={email}
                  onChange={(event) => setEmail(event.target.value)}
                />
              ) : null}
              <p className="git-change-note">
                Used for this commit only. To save them, run{' '}
                <code>git config --global user.name</code> and{' '}
                <code>user.email</code> in a terminal.
              </p>
            </fieldset>
          ) : null}
          {state.operation ? (
            <p className="git-change-note is-error" role="alert">
              A {state.operation} is in progress. Finish it in a terminal.
            </p>
          ) : null}
          {state.skippedHooks.length > 0 ? (
            <p className="git-change-note">
              Not run: your {state.skippedHooks.join(', ')}{' '}
              {state.skippedHooks.length === 1 ? 'hook' : 'hooks'}. Hooks can run code
              from the project, so commits made here skip them. Commit in a terminal
              when they must run.
            </p>
          ) : null}
          {state.signingSkipped ? (
            <p className="git-change-note">
              Your Git settings ask for signed commits. Commits made here are not signed.
            </p>
          ) : null}
          <Button type="submit" size="sm" disabled={!canCommit}>
            {busy ? 'Working…' : `Commit ${stagedCount} staged`}
          </Button>
        </form>
      ) : null}

      {summary && !needsTrust ? (
        <button
          type="button"
          className="git-changes-revoke"
          title="Revoke Git access for this project"
          onClick={() => void revokeTrust()}
        >
          <SquareArrowOutUpRight size={11} aria-hidden="true" />
          Revoke Git access
        </button>
      ) : null}
    </section>
  )
}
