import {
  FileCode2,
  FolderGit2,
  FolderOpen,
  MousePointerClick,
  Play,
} from 'lucide-react'
import { Button } from '@/components/ui/button'

export type WorkspaceOnboardingProps = {
  projectPath: string
  busy: boolean
  onChooseProject: () => void
  onFocusProject: () => void
}

export function WorkspaceOnboarding({
  projectPath,
  busy,
  onChooseProject,
  onFocusProject,
}: WorkspaceOnboardingProps) {
  const selected = projectPath.trim()
  return (
    <section
      className="workspace-onboarding"
      aria-labelledby="workspace-onboarding-title"
    >
      <div className="onboarding-card">
        <div className="onboarding-intro">
          <span className="onboarding-mark" aria-hidden="true">
            <FolderGit2 size={20} />
          </span>
          <p className="pane-kicker">Local workspace</p>
          <h2 id="workspace-onboarding-title">
            Start with a local project
          </h2>
          <p className="onboarding-lead">
            Elucid follows a real action through the preview, network, backend
            and the source it came from. Choose a folder, then start it in Local
            Control.
          </p>
          {selected ? (
            <p className="onboarding-selected">
              Selected folder <code title={selected}>{selected}</code>
            </p>
          ) : null}
          <div className="onboarding-actions">
            <Button
              type="button"
              className="onboarding-primary"
              disabled={busy}
              onClick={onChooseProject}
            >
              <FolderOpen size={14} aria-hidden="true" />
              Choose project folder
            </Button>
            {!selected ? (
              <button
                type="button"
                className="onboarding-link"
                onClick={onFocusProject}
              >
                Or type a path in Local Control
              </button>
            ) : null}
          </div>
          <p className="onboarding-hint">
            After choosing a folder, press <strong>Start</strong> in Local
            Control.
          </p>
        </div>

        <ol className="onboarding-steps" aria-label="How Elucid works">
          <li className="onboarding-step">
            <span className="onboarding-step-icon" aria-hidden="true">
              <FolderGit2 size={15} />
            </span>
            <span className="onboarding-step-copy">
              <strong>Choose a project</strong>
              <span>Open a local folder; Elucid indexes it in the background.</span>
            </span>
          </li>
          <li className="onboarding-step">
            <span className="onboarding-step-icon" aria-hidden="true">
              <Play size={15} />
            </span>
            <span className="onboarding-step-copy">
              <strong>Start a session</strong>
              <span>Press Start to launch the detected plan, or customize the launch any time.</span>
            </span>
          </li>
          <li className="onboarding-step">
            <span className="onboarding-step-icon" aria-hidden="true">
              <MousePointerClick size={15} />
            </span>
            <span className="onboarding-step-copy">
              <strong>Use the preview</strong>
              <span>Click a control and Elucid records the real flow.</span>
            </span>
          </li>
          <li className="onboarding-step">
            <span className="onboarding-step-icon" aria-hidden="true">
              <FileCode2 size={15} />
            </span>
            <span className="onboarding-step-copy">
              <strong>Open the source</strong>
              <span>Select an action or step to jump to the code that produced it.</span>
            </span>
          </li>
        </ol>
      </div>
    </section>
  )
}
