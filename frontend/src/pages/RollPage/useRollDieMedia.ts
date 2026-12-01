import { useCallback, useState } from 'react'
import { isFunction, isWindowDefined } from '../../utils/runtimeChecks'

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
 * Presentation-only media state for Roll: the durable settle signal and the
 * single reduced-motion decision. The die unmounts when Rate opens, so the
 * exact face/issue that settled is mirrored on the persistent workspace
 * (#6031). The decorative cover flights live in `useRateTransition`.
 */
export function useRollDieMedia() {
  const [settleSignal, setSettleSignal] = useState<RollSettleSignal | null>(null)

  // One reduced-motion decision for the die, the cover flight and the spin
  // settle path; every one of them reaches the same authoritative result.
  const reducedMotion = prefersReducedMotion()

  const settleDie = useCallback((signal: RollSettleSignal) => setSettleSignal(signal), [])
  const resetSettleSignal = useCallback(() => setSettleSignal(null), [])

  return { reducedMotion, settleSignal, settleDie, resetSettleSignal }
}
