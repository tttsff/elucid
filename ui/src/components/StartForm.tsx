import { FolderOpen, LoaderCircle, PanelLeftClose, Play, Square } from 'lucide-react'
import type { ProjectSummary } from '../types'
import type { LaunchChoice } from '../launch'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { PaneCollapseButton } from './PaneChrome'

export type StartFormBusyAction = 'open' | 'start' | 'stop' | null

export type StartFormProps = {
  projectPath: string
  summary: ProjectSummary | null
  launch: LaunchChoice
  launchLoading: boolean
  sessionActive: boolean
  busy: boolean
  busyAction: StartFormBusyAction
  stopDisabled?: boolean
  error: string | null
  onProjectPathChange: (value: string) => void
  onChooseProjectFolder: () => void
  onOpenProject: () => void
  onStart: () => void
  onStop: () => void
  onCustomize: () => void
  onSetUpLaunch: () => void
  onUseDetected: () => void
  onUseSaved: () => void
  onCollapse?: () => void
  collapseDisabled?: boolean
}

function sourceLabel(launch: LaunchChoice): string {
  switch (launch.source) {
    case 'saved':
      return 'Saved plan'
    case 'detected':
      return 'Detected plan'
    case 'manual':
      return 'Manual command'
    default:
      return 'Launch'
  }
}

/** A manual selection with a blank program formats to a quoted empty token. */
function manualCommandSet(command: string | null): boolean {
  if (command === null) return false
  const trimmed = command.trim()
  return trimmed !== "''" && !trimmed.startsWith("'' ")
}

export function StartForm({
  projectPath,
  summary,
  launch,
  launchLoading,
  sessionActive,
  busy,
  busyAction,
  stopDisabled = false,
  error,
  onProjectPathChange,
  onChooseProjectFolder,
  onOpenProject,
  onStart,
  onStop,
  onCustomize,
  onSetUpLaunch,
  onUseDetected,
  onUseSaved,
  onCollapse,
  collapseDisabled = false,
}: StartFormProps) {
  const trimmedProjectPath = projectPath.trim()
  const chooseDisabled = busy || sessionActive
  const canOpenTypedProject =
    trimmedProjectPath.length > 0 &&
    (summary === null || summary.root !== trimmedProjectPath)
  const startDisabled =
    launchLoading || busy || summary === null || !launch.startEnabled
  const stopDisabledNow = !sessionActive || stopDisabled

  return (
    <section className="start-form" aria-label="Project and session">
      <header className="section-head section-head-with-action">
        <div>
          <p className="section-kicker">Local control</p>
          <h2 className="section-title">Project &amp; session</h2>
        </div>
        {onCollapse ? (
          <PaneCollapseButton
            label="Local Control"
            icon={<PanelLeftClose size={14} aria-hidden="true" />}
            onCollapse={onCollapse}
            disabled={collapseDisabled}
          />
        ) : null}
      </header>

      <form
        className="project-form"
        onSubmit={(event) => {
          event.preventDefault()
          if (busy || sessionActive) return
          if (trimmedProjectPath.length === 0) {
            onChooseProjectFolder()
            return
          }
          if (canOpenTypedProject) onOpenProject()
        }}
      >
        <label className="form-label" htmlFor="project-path">
          Project path
        </label>
        <Input
          id="project-path"
          className="control-input"
          value={projectPath}
          onChange={(event) => onProjectPathChange(event.target.value)}
          placeholder="/path/to/project"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          autoFocus
        />

        <div className="project-actions">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="open-button"
            disabled={chooseDisabled}
            onClick={onChooseProjectFolder}
          >
            <FolderOpen size={13} aria-hidden="true" />
            Choose project
          </Button>
        </div>

        {summary === null ? (
          <p className="project-picker-hint">
            Choose a folder or type a path and press Enter to open it; the
            detected launch appears in the card below.
          </p>
        ) : null}
      </form>

      {summary !== null && !sessionActive ? (
        <section className="launch-card" aria-label="Launch">
          {launchLoading ? (
            <p className="launch-loading" role="status">
              Detecting launch…
            </p>
          ) : launch.mode === 'manual' ? (
            <>
              <p className="launch-source">{sourceLabel(launch)}</p>
              {manualCommandSet(launch.command) ? (
                <code className="launch-command">{launch.command}</code>
              ) : (
                <p className="launch-empty">No manual command is set.</p>
              )}
              {launch.port !== null ? (
                <p className="launch-port">Port {launch.port}</p>
              ) : null}
              <div className="launch-actions">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={onCustomize}
                >
                  Customize launch
                </Button>
              </div>
            </>
          ) : launch.source === null ? (
            <>
              <p className="launch-empty">No runnable commands detected.</p>
              <div className="launch-actions">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={onSetUpLaunch}
                >
                  Set up launch
                </Button>
              </div>
            </>
          ) : (
            <>
              <p className="launch-source">{sourceLabel(launch)}</p>
              {launch.title !== null ? (
                <p className="launch-title">{launch.title}</p>
              ) : null}
              {launch.command !== null ? (
                <code className="launch-command">{launch.command}</code>
              ) : null}
              {launch.port !== null ? (
                <p className="launch-port">Port {launch.port}</p>
              ) : null}
              <div className="launch-actions">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={onCustomize}
                >
                  Customize launch
                </Button>
                {launch.source === 'saved' && launch.changed && launch.hasDetected ? (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={onUseDetected}
                  >
                    Use detected launch
                  </Button>
                ) : null}
                {launch.source === 'detected' && launch.hasSaved ? (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={onUseSaved}
                  >
                    Use saved launch
                  </Button>
                ) : null}
              </div>
            </>
          )}
        </section>
      ) : null}

      <div className="form-actions">
        {sessionActive ? (
          <Button
            type="button"
            variant="outline"
            className="run-button stop-button"
            disabled={stopDisabledNow}
            aria-busy={busyAction === 'stop'}
            onClick={onStop}
          >
            {busyAction === 'stop' ? (
              <LoaderCircle className="spin" aria-hidden="true" />
            ) : (
              <Square aria-hidden="true" />
            )}
            {busyAction === 'stop' ? 'Stopping…' : 'Stop'}
          </Button>
        ) : (
          <Button
            type="button"
            className="run-button start-button"
            disabled={startDisabled}
            aria-busy={busyAction === 'start'}
            onClick={onStart}
          >
            {busyAction === 'start' ? (
              <LoaderCircle className="spin" aria-hidden="true" />
            ) : (
              <Play aria-hidden="true" />
            )}
            {busyAction === 'start' ? 'Starting…' : 'Start'}
          </Button>
        )}
      </div>

      {error ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  )
}
