import type { DiceSpecialFaceKind } from '../../components/diceSpecialFaces'

/**
 * Recovery-only upper bound so an unavailable renderer can never spin forever.
 * Normal motion settles inside the 500 ms launch envelope (a late response
 * finishes its bounded landing well under this watchdog), so a healthy
 * renderer reports its real final frame before Rate can open.
 */
export const ROLL_SETTLE_TIMEOUT_MS = 1600

/** Brief lower-third pause on an action landing before the next commanded face. */
export const ROLL_ACTION_ANNOUNCE_MS = 800

/** The lower-third announcement for one intermediate action landing (#6793). */
export interface RollLandingAnnouncement {
  face: number
  kind: DiceSpecialFaceKind
  label: string
  detail: string | null
}
