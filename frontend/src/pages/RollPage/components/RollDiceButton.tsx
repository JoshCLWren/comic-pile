import {
  useEffect,
  useRef,
  useState,
  type ComponentType,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
  type TouchEvent,
} from 'react'
import LazyDice3D from '../../../components/LazyDice3D'
import { isDiceSide } from '../../../components/diceTypes'
import type { Dice3DProps, DiceFaceArt, DiceLaunchContext, DiceSpinCommand } from '../../../components/diceTypes'
import { createDiceLaunchContext } from '../../../components/diceThrowMotion'
import type { RollLandingAnnouncement } from '../useRollActions'
import {
  diceSpecialFaceAriaLabel,
  diceSpecialFaceLabel,
  diceSpecialFaceTargetLabel,
  normalizeDiceSpecialFace,
} from '../../../components/diceSpecialFaces'
import { NIGHT_SHIFT_DIE_COLOR } from '../../../components/diceRenderConfig'
import { resolveHeroFov } from '../rollStageLayout'
import { useRollAwaitingFace } from '../useRollAwaitingFace'
import { rollSecondaryActionClass } from '../actionClasses'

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
  /** Stable launch context for the accepted draw's throw (#7234). */
  launch?: DiceLaunchContext | null
  onSettled?: ((token: number, face: number) => void) | null
  reducedMotion?: boolean
  /** Presentation-only face override for the reverse transition (#6031). */
  presentationFace?: number | null
  /** Renderer seam: tests inject a stub; production uses the lazy Three.js die. */
  DieRenderer?: ComponentType<Dice3DProps>
  /**
   * Brief lower-third announcement for an intermediate action landing in the
   * authoritative sequence (#6793). Shown even while the sequence is still
   * rolling, so the reader sees what the die landed on before the next face.
   */
  announcement?: RollLandingAnnouncement | null
  onRoll: (launch: DiceLaunchContext) => void
  /** Ask again for an answer that is very late (#7522). */
  onRetry?: () => void
}

/** Normalize a client point into [-1, 1] local coordinates around the button center. */
function localActivationCoordinates(
  button: HTMLButtonElement,
  clientX: number,
  clientY: number,
) {
  const rect = button.getBoundingClientRect()
  const width = rect.width > 0 ? rect.width : 1
  const height = rect.height > 0 ? rect.height : 1
  return {
    x: ((clientX - rect.left) / width) * 2 - 1,
    y: ((clientY - rect.top) / height) * 2 - 1,
  }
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
  launch = null,
  onSettled = null,
  reducedMotion = false,
  presentationFace = null,
  announcement = null,
  DieRenderer = LazyDice3D,
  onRoll,
  onRetry,
}: RollDiceButtonProps) {
  const [previewFace, setPreviewFace] = useState<number | null>(null)
  const idlePointer = useRef<{ x: number; y: number } | null>(null)
  const [hasFocus, setHasFocus] = useState(false)
  const pointerActivationRef = useRef<{ x: number; y: number } | null>(null)
  // `previewFace` bridges the renderer's last announced face into the idle
  // caption. While a roll is on screen the renderer keeps that face as the
  // winner, but Cancel roll / rate / snooze discard the offer and the die
  // returns to its idle showcase: the stale winner would otherwise keep naming
  // a face the die no longer shows (#7389). Drop the preview exactly when the
  // rolled state clears so the idle caption falls back to the authoritative
  // idle face and the renderer can re-announce the visible one.
  const wasRolledRef = useRef(hasRolled)
  useEffect(() => {
    if (wasRolledRef.current && !hasRolled) setPreviewFace(null)
    wasRolledRef.current = hasRolled
  }, [hasRolled])
  const displaySides = isDiceSide(sides) ? sides : 6
  // The caption must name the face the renderer actually shows (#7389).
  // `presentationFace` is a presentation-only reverse-transition override
  // and is ignored for the caption whenever the roll is discarded or in
  // flight; the caption source is the authoritative `value` while a roll
  // is live, and the renderer's `onPreviewFace` report once the roll is
  // discarded.
  // A discarded roll's announced winner is not visible, so suppress the
  // stale preview in the render that already sees the cleared roll (the
  // effect above also clears the stored preview).
  const rollDiscarded = wasRolledRef.current && !hasRolled
  const captionPreviewFace = rollDiscarded ? null : previewFace
  const focused = faceArt?.find((entry) => entry.face === (isRolling || hasRolled ? value : captionPreviewFace)) ?? faceArt?.[0]
  const focusedAction = normalizeDiceSpecialFace(focused?.action)
  const isCoin = displaySides === 2
  const label = isCoin ? 'Flip the coin' : `Roll the d${displaySides}`
  const tooltip = isCoin ? 'Click to flip' : 'Click to roll'
  const hint = isCoin ? 'Tap the coin to flip' : 'Tap the die to roll'
  const awaitingFace = useRollAwaitingFace(isRolling && spin == null, launch)
  // `presentationFace` is a presentation-only reverse-transition override
  // (orient the die to the return target after Rate). It must reach the
  // renderer even when the roll has been discarded, but the caption must not
  // use it — the caption uses the authoritative idle/preview face, never the
  // reverse-transition target.
  const diePresentationFace = isRolling ? null : presentationFace
  const boundedValue = Math.max(
    1,
    Math.min((diePresentationFace ?? value) || 1, displaySides),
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
    pointerActivationRef.current = null
    if (!disabled && !isRolling) onRoll(createDiceLaunchContext(0, 0))
  }

  const handleHover = (event: PointerEvent<HTMLButtonElement>) => {
    if (event.pointerType !== 'mouse') return
    idlePointer.current = localActivationCoordinates(event.currentTarget, event.clientX, event.clientY)
  }

  const handlePointerDown = (event: PointerEvent<HTMLButtonElement>) => {
    pointerActivationRef.current = localActivationCoordinates(
      event.currentTarget,
      event.clientX,
      event.clientY,
    )
  }

  const handleTouchStart = (event: TouchEvent<HTMLButtonElement>) => {
    const touch = event.touches[0]
    if (touch) {
      pointerActivationRef.current = localActivationCoordinates(
        event.currentTarget,
        touch.clientX,
        touch.clientY,
      )
    }
  }

  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    const pointer = pointerActivationRef.current
    pointerActivationRef.current = null
    if (disabled || isRolling) return
    const hasClickPoint = event.clientX !== 0 || event.clientY !== 0
    const coordinates = hasClickPoint
      ? localActivationCoordinates(event.currentTarget, event.clientX, event.clientY)
      : pointer ?? { x: 0, y: 0 }
    onRoll(createDiceLaunchContext(coordinates.x, coordinates.y))
  }

  return (
    <div className="roll-dice-zone">
      <button
        id="main-die-3d"
        ref={dieRef}
        type="button"
        onClick={handleClick}
        onKeyDown={handleKeyDown}
        onPointerDown={handlePointerDown}
        onTouchStart={handleTouchStart}
        onPointerEnter={handleHover}
        onPointerMove={handleHover}
        onPointerLeave={() => { idlePointer.current = null }}
        onFocus={() => setHasFocus(idlePointer.current === null)}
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
          <DieRenderer
            sides={displaySides}
            value={boundedValue}
            isRolling={isRolling}
            showValue={false}
            color={NIGHT_SHIFT_DIE_COLOR}
            faceArt={faceArt}
            heroFov={resolveHeroFov(displaySides)}
            spin={spin}
            launch={launch}
            onSettled={onSettled}
            reducedMotion={reducedMotion}
            // Continuous idle rotation (#7233) pauses only for keyboard focus.
            // A pointer that happens to rest over the die after the size menu
            // closes must not freeze the showcase (it left some denominations
            // static on short canvases, #6045).
            idlePaused={hasFocus}
            idlePointer={idlePointer}
            onPreviewFace={setPreviewFace}
          />
        </span>
      </button>
      <div
        className="roll-dice-caption"
        data-testid="roll-dice-caption"
        data-preview={!isRolling && !hasRolled && !announcement && focused ? true : undefined}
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
            <span className="roll-dice-caption-meta">
              {!hasRolled && 'In this roll'}
              <span className={hasRolled ? undefined : 'sr-only'}>{!hasRolled && ': '}Face {focused.face} of {displaySides}</span>
            </span>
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
        {(isRolling || !hasRolled) && (
          <span className="roll-dice-hint" data-awaiting-face={awaitingFace ? 'true' : undefined}>
            {awaitingFace ? 'Still finding your comic…' : isRolling ? 'Rolling…' : hint}
          </span>
        )}
        {awaitingFace && onRetry && (
          <button type="button" className={rollSecondaryActionClass} onClick={onRetry}>Try again</button>
        )}
      </div>
    </div>
  )
}
