import { VoiceBar } from './VoiceBar'
import { VoiceSetup } from './VoiceSetup'

/** Voice mode: the bar over the desktop, or the page that sets it up. */
export function VoiceMode({
  onExit,
  compact = false,
  onSetup,
  onStart,
  onOpenModels,
}: {
  onExit: () => void
  compact?: boolean
  onSetup?: () => void
  onStart?: () => void
  onOpenModels?: () => void
}) {
  return compact ? (
    <VoiceBar onExit={onExit} onSetup={onSetup} />
  ) : (
    <VoiceSetup onExit={onExit} onStart={onStart} onOpenModels={onOpenModels} />
  )
}
