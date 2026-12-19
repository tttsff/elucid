import { useState } from 'react'
import { Play, Square } from 'lucide-react'
import type { SessionInfo, TerminalCommand, TerminalResult } from '../types'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

export type TerminalPaneProps = {
  session: SessionInfo | null
  busy: boolean
  error: string | null
  result: TerminalResult | null
  onRun: (request: TerminalCommand) => void
  onStop?: () => void
  stopDisabled?: boolean
}

export function TerminalPane({
  session,
  busy,
  error,
  result,
  onRun,
  onStop,
  stopDisabled = false,
}: TerminalPaneProps) {
  const [program, setProgram] = useState('')
  const [args, setArgs] = useState('')

  function submit() {
    const value = program.trim()
    if (!value || !session || busy) return
    onRun({ program: value, args: args.trim().length === 0 ? [] : args.trim().split(/\s+/) })
  }

  return (
    <section className="terminal-pane" aria-label="Terminal">
      <header className="section-head">
        <p className="section-kicker">Session</p>
        <h2 className="section-title">Terminal</h2>
      </header>
      <p className="terminal-note">
        Runs in the project with the active session environment. It is recorded as a process
        Action; values are captured only in the command you type.
      </p>
      <form
        className="terminal-form"
        onSubmit={(event) => {
          event.preventDefault()
          submit()
        }}
      >
        <label className="form-label" htmlFor="terminal-program">
          Program
        </label>
        <Input
          id="terminal-program"
          value={program}
          onChange={(event) => setProgram(event.target.value)}
          placeholder="node"
          autoComplete="off"
          spellCheck={false}
        />
        <label className="form-label" htmlFor="terminal-args">
          Arguments
        </label>
        <Input
          id="terminal-args"
          value={args}
          onChange={(event) => setArgs(event.target.value)}
          placeholder="--version"
          autoComplete="off"
          spellCheck={false}
        />
        <Button type="submit" className="terminal-run" disabled={busy || !session || program.trim().length === 0}>
          <Play aria-hidden="true" />
          {busy ? 'Running…' : 'Run command'}
        </Button>
      </form>
      {session && onStop ? (
        <Button
          type="button"
          variant="outline"
          className="terminal-stop"
          disabled={stopDisabled}
          onClick={onStop}
        >
          <Square aria-hidden="true" />
          Stop session
        </Button>
      ) : null}
      {!session ? <p className="terminal-empty">Start a session to use the terminal.</p> : null}
      {error ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
      {result ? (
        <div className="terminal-result" role="status">
          <p>
            <strong>Exit {result.exitCode ?? 'none'}</strong> · {result.status} ·{' '}
            {result.durationMs} ms
            <span className="terminal-action">Action {result.actionId}</span>
          </p>
          {result.error ? (
            <p className="form-error" role="alert">
              {result.error}
            </p>
          ) : null}
          <pre className="terminal-output" aria-label="Terminal output">
            {result.output.length > 0 ? result.output.join('\n') : 'No output.'}
          </pre>
        </div>
      ) : null}
    </section>
  )
}
