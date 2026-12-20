import { FolderOpen, LoaderCircle, PanelLeftClose, Play, Square } from 'lucide-react'
import type { ProjectSummary } from '../types'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { PaneCollapseButton } from './PaneChrome'

export type StartFormBusyAction = 'open' | 'start' | 'stop' | null

export type StartFormProps = {
  projectPath: string
  program: string
  args: string
  port: string
  summary: ProjectSummary | null
  sessionActive: boolean
  busy: boolean
  busyAction: StartFormBusyAction
  stopDisabled?: boolean
  error: string | null
  onProjectPathChange: (value: string) => void
  onChooseProjectFolder: () => void
  onProgramChange: (value: string) => void
  onArgsChange: (value: string) => void
  onPortChange: (value: string) => void
  onOpenProject: () => void
  onStart: () => void
  onStop: () => void
  onCollapse?: () => void
  collapseDisabled?: boolean
}

function countLabel(count: number, singular: string, plural: string): string {
  return `${count} ${count === 1 ? singular : plural}`
}

export function StartForm({
  projectPath,
  program,
  args,
  port,
  summary,
  sessionActive,
  busy,
  busyAction,
  stopDisabled = false,
  error,
  onProjectPathChange,
  onChooseProjectFolder,
  onProgramChange,
  onArgsChange,
  onPortChange,
  onOpenProject,
  onStart,
  onStop,
  onCollapse,
  collapseDisabled = false,
}: StartFormProps) {
  const trimmedProjectPath = projectPath.trim()
  const chooseDisabled = busy || sessionActive
  const startProjectDisabled =
    busy || sessionActive || trimmedProjectPath.length === 0
  const canStartSelectedProject =
    trimmedProjectPath.length > 0 &&
    (summary === null || summary.root !== trimmedProjectPath)
  const startDisabled = busy || sessionActive || summary === null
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
          if (canStartSelectedProject) onOpenProject()
          else onChooseProjectFolder()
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

        <div className="project-meta-row">
          {summary ? (
            <div className="project-summary" aria-live="polite">
              <span>
                <strong>{countLabel(summary.files, 'file', 'files')}</strong>
              </span>
              <span>
                <strong>
                  {countLabel(summary.ucmNodes, 'UCM node', 'UCM nodes')}
                </strong>
              </span>
              <span>
                <strong>{countLabel(summary.ucmEdges, 'edge', 'edges')}</strong>
              </span>
            </div>
          ) : (
            <span className="project-summary-empty">No project open</span>
          )}
          <div className="project-actions">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="open-button"
              disabled={chooseDisabled}
              title="Choose a project folder in the file explorer"
              onClick={onChooseProjectFolder}
            >
              <FolderOpen aria-hidden="true" />
              Open project
            </Button>
            {canStartSelectedProject ? (
              <Button
                type="submit"
                size="sm"
                className="open-button start-project-button"
                disabled={startProjectDisabled}
                aria-busy={busyAction === 'open'}
                aria-label="Start project"
                title="Open the selected project"
              >
                {busyAction === 'open' ? (
                  <LoaderCircle className="spin" aria-hidden="true" />
                ) : (
                  <Play aria-hidden="true" />
                )}
                {busyAction === 'open' ? 'Starting…' : 'Start'}
              </Button>
            ) : null}
          </div>
        </div>
        {summary === null ? (
          <p className="project-picker-hint">
            Open project opens the file explorer. Choose a folder there (or
            type a path), then press Start.
          </p>
        ) : null}
      </form>

      <form
        className="session-form"
        onSubmit={(event) => {
          event.preventDefault()
          if (!startDisabled) onStart()
        }}
      >
        <div className="session-heading">
          <span className="form-label">Manual session</span>
          <span className="form-note">one local process</span>
        </div>

        <div className="field-row">
          <div className="field">
            <label className="form-label" htmlFor="program">
              Program
            </label>
            <Input
              id="program"
              className="control-input"
              value={program}
              onChange={(event) => onProgramChange(event.target.value)}
              placeholder="e.g. node"
              autoComplete="off"
              autoCapitalize="off"
              spellCheck={false}
            />
          </div>
          <div className="field">
            <label className="form-label" htmlFor="port">
              Port
            </label>
            <Input
              id="port"
              className="control-input"
              value={port}
              onChange={(event) => onPortChange(event.target.value)}
              placeholder="e.g. 8787"
              inputMode="numeric"
              autoComplete="off"
              spellCheck={false}
            />
          </div>
        </div>

        <div className="field field-full">
          <label className="form-label" htmlFor="args">
            Arguments
          </label>
          <Input
            id="args"
            className="control-input"
            value={args}
            onChange={(event) => onArgsChange(event.target.value)}
            placeholder="e.g. server.mjs"
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
          />
        </div>

        <div className="form-actions">
          <Button
            type="submit"
            className="run-button start-button"
            disabled={startDisabled}
            aria-busy={busyAction === 'start'}
          >
            {busyAction === 'start' ? (
              <LoaderCircle className="spin" aria-hidden="true" />
            ) : (
              <Play aria-hidden="true" />
            )}
            {busyAction === 'start' ? 'Starting…' : 'Start'}
          </Button>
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
        </div>
      </form>

      {error ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  )
}
