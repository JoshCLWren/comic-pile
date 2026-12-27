import type { NonDieSelectionAnimation } from './types'

const LABELS: Record<NonDieSelectionAnimation, string> = {
  wheel: 'Prize wheel',
  longbox: 'Longbox flip',
  deck: 'Shuffled deck',
  grid: 'Grid highlight',
}

interface SelectionAnimationPlaceholderProps {
  animation: NonDieSelectionAnimation
  isRolling: boolean
  resultLabel?: string | null
}

/**
 * Framework placeholder for non-die selection animations.
 * Real animations (wheel/longbox/deck/grid) land in sibling issues; this keeps
 * the contract wired: a pre-decided result is revealed after playback.
 */
export function SelectionAnimationPlaceholder({
  animation,
  isRolling,
  resultLabel,
}: SelectionAnimationPlaceholderProps) {
  return (
    <div
      className="roll-selection-animation-placeholder"
      data-testid="selection-animation-placeholder"
      data-selection-animation={animation}
      data-rolling={isRolling ? 'true' : 'false'}
      aria-busy={isRolling}
      aria-label={`${LABELS[animation]} selection animation`}
    >
      <div className="roll-selection-animation-placeholder-label">
        {LABELS[animation]}
      </div>
      <div className="roll-selection-animation-placeholder-status">
        {isRolling ? 'Revealing your pick…' : (resultLabel ?? 'Ready')}
      </div>
    </div>
  )
}
