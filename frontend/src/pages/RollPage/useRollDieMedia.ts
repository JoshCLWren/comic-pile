import { useCallback, useEffect, useState } from 'react'
import { isFunction, isWindowDefined } from '../../utils/runtimeChecks'
import type { CoverFlightState } from './components/CoverFlight'

export interface RollSettleSignal {
  face: number
  issueId: number | null
  threadId: number | null
}

/**
 * Decorative motion is skipped for reduced-motion readers; the outcome is not.
 * `matchMedia` is decoded with the runtimeChecks contract helper rather than a
 * bare `typeof` guard: a function at this DOM boundary is the browser's
 * `MediaQueryList` factory, so `.matches` is a boolean preference.
 */
function prefersReducedMotion(): boolean {
  return (
    isWindowDefined() &&
    isFunction(window.matchMedia) &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

/**
 * Presentation-only media state for Roll: the decorative cover flight and the
 * durable settle signal. The die unmounts when Rate opens, so the exact
 * face/issue that settled is mirrored on the persistent workspace (#6031).
 */
export function useRollDieMedia(isRatingView: boolean) {
  // Presentation-only transition state. The roll mutation and its authoritative
  // winner are untouched by this capture; a missing cover or reduced motion
  // simply skips the decorative expansion.
  const [coverFlight, setCoverFlight] = useState<CoverFlightState | null>(null)
  const [settleSignal, setSettleSignal] = useState<RollSettleSignal | null>(null)

  // One reduced-motion decision for the die, the cover flight and the spin
  // settle path; every one of them reaches the same authoritative result.
  const reducedMotion = prefersReducedMotion()

  const captureCoverFlight = useCallback((threadId: number): CoverFlightState | null => {
    if (prefersReducedMotion()) return null
    const cover = document.querySelector<HTMLElement>(
      `[data-roll-face][data-roll-thread-id="${threadId}"]`,
    )
    const rect = cover?.getBoundingClientRect()
    const image = cover?.querySelector<HTMLImageElement>('.roll-cover-art')
    const url = image?.currentSrc || image?.getAttribute('src')
    if (!rect || rect.width === 0 || !url) return null
    return {
      url,
      rect: { left: rect.left, top: rect.top, width: rect.width, height: rect.height },
    }
  }, [])

  useEffect(() => {
    if (!isRatingView) setCoverFlight(null)
  }, [isRatingView])

  const finishCoverFlight = useCallback(() => setCoverFlight(null), [])
  const enterCoverFlight = useCallback(
    (threadId: number | null) => setCoverFlight(threadId != null ? captureCoverFlight(threadId) : null),
    [captureCoverFlight],
  )
  const settleDie = useCallback((signal: RollSettleSignal) => setSettleSignal(signal), [])
  const resetSettleSignal = useCallback(() => setSettleSignal(null), [])

  // Mirrored on the workspace so the settled identity survives the die unmount.
  const settleAttributes: Record<string, string | number> =
    settleSignal == null
      ? {}
      : {
          'data-roll-settled-face': settleSignal.face,
          'data-roll-settled-issue-id': String(settleSignal.issueId ?? ''),
          'data-roll-settled-thread-id': String(settleSignal.threadId ?? ''),
        }

  return {
    coverFlight,
    captureCoverFlight,
    enterCoverFlight,
    finishCoverFlight,
    reducedMotion,
    settleDie,
    resetSettleSignal,
    settleAttributes,
  }
}
