import type { ReactNode } from 'react'

export function PaneCollapseButton({
  label,
  icon,
  onCollapse,
  disabled = false,
}: {
  label: string
  icon: ReactNode
  onCollapse: () => void
  disabled?: boolean
}) {
  return (
    <button
      type="button"
      className="pane-header-button pane-collapse-button"
      aria-label={`Hide ${label}`}
      title={disabled ? `At least one pane must stay open` : `Hide ${label}`}
      disabled={disabled}
      onClick={onCollapse}
    >
      {icon}
    </button>
  )
}

export function CollapsedPaneStrip({
  label,
  icon,
  side,
  onExpand,
}: {
  label: string
  icon: ReactNode
  side: 'left' | 'center' | 'right'
  onExpand: () => void
}) {
  return (
    <div className={`collapsed-pane collapsed-pane-${side}`}>
      <button
        type="button"
        className="collapsed-pane-button pane-header-button"
        aria-label={`Show ${label}`}
        title={`Show ${label}`}
        onClick={onExpand}
      >
        {icon}
        <span className="collapsed-pane-label">{label}</span>
      </button>
    </div>
  )
}
