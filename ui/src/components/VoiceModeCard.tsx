import { Mic, Play, ShieldCheck, Sparkles } from 'lucide-react'
import { Button } from './ui/button'

export function VoiceModeCard({
  onOpen,
  onConfigure,
}: {
  onOpen: () => void
  onConfigure?: () => void
}) {
  return (
    <section className="voice-onboarding-card" aria-labelledby="voice-onboarding-title">
      <div className="onboarding-intro">
        <span className="onboarding-mark" aria-hidden="true">
          <Mic size={20} />
        </span>
        <p className="pane-kicker">Voice workspace</p>
        <h2 id="voice-onboarding-title">Talk to Elucid</h2>
        <p className="onboarding-lead">
          Use your voice to plan, act and check work alongside your projects.
          Choose paid APIs or local models, with local or remote speech.
        </p>
        <div className="onboarding-actions">
          <Button type="button" className="onboarding-primary" onClick={onOpen}>
            <Mic size={14} aria-hidden="true" />
            Open voice mode
          </Button>
          {onConfigure ? (
            <Button type="button" variant="ghost" size="sm" className="voice-configure-button" onClick={onConfigure}>
              Configure voice
            </Button>
          ) : null}
        </div>
        <p className="onboarding-hint">
          Paid APIs or local models · local or remote speech · approvals and undo.
        </p>
      </div>
      <ol className="onboarding-steps voice-onboarding-steps" aria-label="What voice mode can do">
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><Mic size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Speak or type</strong>
            <span>Record a command or write it directly.</span>
          </span>
        </li>
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><Sparkles size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Choose a model</strong>
            <span>Paid APIs and local models, with model selection.</span>
          </span>
        </li>
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><ShieldCheck size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Stay in control</strong>
            <span>Approvals, stop, undo and safety checks.</span>
          </span>
        </li>
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><Play size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Act and check</strong>
            <span>Look, act, check and stop with visible results.</span>
          </span>
        </li>
      </ol>
    </section>
  )
}
