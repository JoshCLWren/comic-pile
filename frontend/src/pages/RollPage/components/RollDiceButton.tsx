import { useState, type KeyboardEvent, type MouseEvent, type RefObject } from 'react'
import LazyDice3D from '../../../components/LazyDice3D'
import { createRollLaunch, isDiceSide } from '../../../components/diceTypes'
import type { DiceFaceArt, DiceRollLaunch, DiceSpinCommand } from '../../../components/diceTypes'
import type { RollLandingAnnouncement } from '../useRollActions'
import {
  diceSpecialFaceAriaLabel,
  diceSpecialFaceLabel,
  diceSpecialFaceTargetLabel,
  normalizeDiceSpecialFace,
} from '../../../components/diceSpecialFaces'
import { NIGHT_SHIFT_DIE_COLOR } from '../../../components/diceRenderConfig'
import { resolveHeroCameraDistance } from '../rollStageLayout'

/**
 * Split the exact issue number off the display title so the truncating title
 * line can never clip the issue identity the lower third must show (#6177).
 */
function splitIdentity(label: string): { title: string; issue: string | null } {
  const match = /^(.*)\s(#\d+)$/.exec(label)
  return match ? { title: match[1], issue: match[2] } : { title: label, issue: null }
}

interface RollDiceButtonProps {  /** Production die size (2/4/6/8/10/12/20). */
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
  /**
   * Brief lower-third announcement for an intermediate action landing in the
   * authoritative sequence (#6793). Shown even while the sequence is still
   * rolling, so the reader sees what the die landed on before the next face.
   */
  announcement?: RollLandingAnnouncement | null
  /** Browser-owned launch context for the current accepted activation (#7234). */
  launch?: DiceRollLaunch | null
  onRoll: (launch: DiceRollLaunch) => void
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
  announcement = null,
  launch = null,
  onRoll,
}: RollDiceButtonProps) {
  const [previewFace, setPreviewFace] = useState<number | null>(null)
  const [hovered, setHovered] = useState(false)
  const [hasFocus, setHasFocus] = useState(false)
  const displaySides = isDiceSide(sides) ? sides : 6
  const focused = faceArt?.find((entry) => entry.face === (isRolling || hasRolled ? value : previewFace)) ?? faceArt?.[0]
  const focusedAction = normalizeDiceSpecialFace(focused?.action)
  const isCoin = displaySides === 2
  const label = isCoin ? 'Flip the coin' : 'Roll the dice'
  const tooltip = isCoin ? 'Click to flip' : 'Click to roll'
  const hint = isCoin ? 'Tap or click to flip' : 'Tap or click to roll'
  const boundedValue = Math.max(
    1,
    Math.min((presentationFace ?? value) || 1, displaySides),
  )
  const focusedLabel = focused ? focused.identityLabel ?? `Face ${focused.face}` : null
  const { title: focusedTitle, issue: focusedIssue } = focusedAction
    ? { title: diceSpecialFaceLabel(focusedAction), issue: null }
    : splitIdentity(focusedLabel ?? '')
  const focusedActionTarget = focusedAction ? diceSpecialFaceTargetLabel(focusedAction) : null
  const accessibleLabel = focusedAction
    ? `${label}. ${diceSpecialFaceAriaLabel(focusedAction)}`
    : label

  // Native buttons already synthesize a click for Enter/Space. Handling the
  // keys explicitly and preventing the default keeps one activation per press
  // in every runtime (including jsdom) without a second roll mutation.
  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== 'Enter' && event.key !== ' ') return
    event.preventDefault()
    if (!disabled && !isRolling) onRoll(createRollLaunch())
  }

  // Pointer activation captures the normalized local click/touch coordinates
  // at the moment of the press; keyboard and assistive clicks (detail 0) use
  // neutral coordinates with fresh entropy (#7234).
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    if (event.detail === 0) {
      onRoll(createRollLaunch())
      return
    }
    const rect = event.currentTarget.getBoundingClientRect()
    if (rect.width <= 0 || rect.height <= 0) {
      onRoll(createRollLaunch())
      return
    }
    const pointerX = (event.clientX - rect.left) / rect.width
    const pointerY = (event.clientY - rect.top) / rect.height
    onRoll(createRollLaunch(pointerX, pointerY))
  }

  return (
    <div className="roll-dice-zone">
      <button
        id="main-die-3d"
        ref={dieRef}
        type="button"
        onClick={handleClick}
        onKeyDown={handleKeyDown}
        onPointerEnter={(event) => { if (event.pointerType === 'mouse') setHovered(true) }}
        onPointerLeave={() => setHovered(false)}
        onFocus={() => setHasFocus(true)}
        onBlur={() => setHasFocus(false)}
        disabled={disabled || isRolling}
        aria-label={accessibleLabel}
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
            idlePaused={hovered || hasFocus}
            launch={launch}
            onPreviewFace={setPreviewFace}
          />
        </span>
      </button>
      <div
        className="roll-dice-caption"
        data-testid="roll-dice-caption"
        data-face-kind={announcement ? 'action' : focusedAction ? 'action' : focused ? 'comic' : undefined}
        data-action-kind={announcement?.kind ?? focusedAction?.kind}
      >
        {announcement && (
          <>
            <span className="roll-dice-caption-meta">Face {announcement.face} of {displaySides}</span>
            <span className="roll-dice-caption-title" data-face-kind="action">
              <span className="roll-dice-caption-title-text">{announcement.label}</span>
            </span>
            {announcement.detail && (
              <span className="roll-dice-caption-action-target">{announcement.detail}</span>
            )}
          </>
        )}
        {!announcement && focused && !isRolling && (
          <>
            <span className="roll-dice-caption-meta">Face {focused.face} of {displaySides}</span>
            <span className="roll-dice-caption-title" data-face-kind={focusedAction ? 'action' : 'comic'}>
              <span className="roll-dice-caption-title-text">{focusedTitle}</span>
              {focusedIssue && (
                <>
                  {' '}
                  <span className="roll-dice-caption-issue">{focusedIssue}</span>
                </>
              )}
            </span>
            {focusedActionTarget && (
              <span className="roll-dice-caption-action-target">{focusedActionTarget}</span>
            )}
          </>
        )}
        <span className="roll-dice-hint">{isRolling ? 'Rolling…' : hint}</span>
      </div>
    </div>
  )
}
