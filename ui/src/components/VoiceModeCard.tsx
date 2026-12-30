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
          Open apps and sites, change the sound, ask about your screen or your
          code. No project needed, and speech stays on this computer.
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
          Swedish and English · talk over it to stop it · asks before it acts.
        </p>
      </div>
      <ol className="onboarding-steps voice-onboarding-steps" aria-label="What voice mode can do">
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><Mic size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Speak or type</strong>
            <span>Just talk; it hears when you are done.</span>
          </span>
        </li>
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><Sparkles size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Your model</strong>
            <span>Local or a paid API. Plain commands need none.</span>
          </span>
        </li>
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><ShieldCheck size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Stay in control</strong>
            <span>Say yes, no or stop at any time.</span>
          </span>
        </li>
        <li className="onboarding-step">
          <span className="onboarding-step-icon" aria-hidden="true"><Play size={15} /></span>
          <span className="onboarding-step-copy">
            <strong>Starts at once</strong>
            <span>Opens things while you are still talking.</span>
          </span>
        </li>
      </ol>
    </section>
  )
}
