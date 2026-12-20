import { SPIN_DURATION_MS } from './diceMotion'

/**
 * Late-response motion (#7413). The throw keeps its 500 ms budget. When the
 * authoritative face is still in flight after that budget, the die must not
 * keep an endless in-place tumble that reads like a result. It coasts to rest
 * and the Roll page shows a calm waiting state until the face arrives.
 */

/** Time constant of the coast after the budget. The die is at rest within about 1 s. */
export const PENDING_COAST_MS = 150
/** Time the die takes to travel back to its home position after the budget. */
export const PENDING_RETURN_MS = 400

/** True when the throw clock has used its whole budget without a face. */
export function isPendingAfterBudget(elapsedMs: number): boolean {
  return elapsedMs > SPIN_DURATION_MS
}

/**
 * Motion clock for the tumble curves. It is the real clock inside the budget.
 * After the budget it slows exponentially, so the tumble speed falls to zero
 * with no jump in pose or speed at the budget edge.
 */
export function pendingMotionClock(elapsedMs: number): number {
  const time = Math.max(0, elapsedMs)
  if (time <= SPIN_DURATION_MS) return time
  const over = time - SPIN_DURATION_MS
  return SPIN_DURATION_MS + PENDING_COAST_MS * (1 - Math.exp(-over / PENDING_COAST_MS))
}

/**
 * Weight for the spatial travel offset. It is 1 inside the budget and eases to
 * 0 with zero slope at both ends, so the die returns home without a jolt.
 */
export function pendingReturnWeight(elapsedMs: number): number {
  const over = Math.max(0, elapsedMs) - SPIN_DURATION_MS
  if (over <= 0) return 1
  const u = Math.min(1, over / PENDING_RETURN_MS)
  return 1 - u * u * (3 - 2 * u)
}
