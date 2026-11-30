import type { KeyboardEvent, RefObject } from 'react'
import LazyDice3D from '../../../components/LazyDice3D'
import { isDiceSide } from '../../../components/diceTypes'
import type { DiceFaceArt, DiceSpinCommand } from '../../../components/diceTypes'
import { NIGHT_SHIFT_DIE_COLOR } from '../../../components/diceRenderConfig'
import { resolveHeroCameraDistance } from '../rollStageLayout'

interface RollDiceButtonProps {
  /** Production die size (2/4/6/8/10/12/20). */
  sides: number
  /** Authoritative face value currently shown by the renderer. */
  value: number
  isRolling: boolean
  hasRolled: boolean
  disabled?: boolean
  dieRef?: RefObject<HTMLButtonElement | null>
  faceArt?: readonly DiceFaceArt[] | null
  /** Authoritative spin-to-face command; one token per activation (#6046). */
  spin?: DiceSpinCommand | null
  onSettled?: ((token: number, face: number) => void) | null
  reducedMotion?: boolean
  /** Presentation-only face override for the reverse transition (#6031). */
  presentationFace?: number | null
  onRoll: () => void
}

/**
 * The die is the only Roll action (issue #5981). The existing Three.js renderer
 * stays mounted inside a real button so keyboard activation, focus, busy and
 * disabled states come from the platform instead of a parallel control. The
 * visible hint and `title` supply the "Click to roll"/"Click to flip" tooltip
 * without adding a second rollback/CTA button.
 */
export function RollDiceButton({
  sides,
  value,
  isRolling,
  hasRolled,
  disabled = false,
  dieRef,
  faceArt = null,
  spin = null,
  onSettled = null,
  reducedMotion = false,
  presentationFace = null,
  onRoll,
}: RollDiceButtonProps) {
  const displaySides = isDiceSide(sides) ? sides : 6
  const isCoin = displaySides === 2
  const label = isCoin ? 'Flip the coin' : 'Roll the dice'
  const tooltip = isCoin ? 'Click to flip' : 'Click to roll'
  const hint = isCoin ? 'Tap or click to flip' : 'Tap or click to roll'
  const boundedValue = Math.max(
    1,
    Math.min((presentationFace ?? value) || 1, displaySides),
  )

  // Native buttons already synthesize a click for Enter/Space. Handling the
  // keys explicitly and preventing the default keeps one activation per press
  // in every runtime (including jsdom) without a second roll mutation.
  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== 'Enter' && event.key !== ' ') return
    event.preventDefault()
    if (!disabled && !isRolling) onRoll()
  }

  return (
    <div className="roll-dice-zone">
      <button
        id="main-die-3d"
        ref={dieRef}
        type="button"
        onClick={onRoll}
        onKeyDown={handleKeyDown}
        disabled={disabled || isRolling}
        aria-label={label}
        aria-busy={isRolling}
        title={tooltip}
        data-roll-primary-action="roll"
        data-testid="main-die-3d"
        className={`${hasRolled ? 'dice-state-rolled' : 'dice-state-idle'} roll-dice-button`}
      >
        <span className="roll-dice-canvas" aria-hidden="true">
          <LazyDice3D
            sides={displaySides}
            value={boundedValue}
            isRolling={isRolling}
            showValue={false}
            color={NIGHT_SHIFT_DIE_COLOR}
            faceArt={faceArt}
            cameraDistance={resolveHeroCameraDistance(displaySides)}
            spin={spin}
            onSettled={onSettled}
            reducedMotion={reducedMotion}
          />
        </span>
      </button>
      <span className="roll-dice-hint" aria-hidden="true">
        {isRolling ? 'Rolling…' : hint}
      </span>
    </div>
  )
}
