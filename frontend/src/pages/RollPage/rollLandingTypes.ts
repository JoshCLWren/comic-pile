import type { RollResponse } from '../../types'
import type { RollFaceSnapshot, RollLandingStep } from './rollSpin'
import { diceSpecialFaceLabel, diceSpecialFaceTargetLabel, type DiceSpecialFaceKind } from '../../components/diceSpecialFaces'

/**
 * Recovery-only upper bound so an unavailable renderer can never spin forever.
 * A landing takes about 2.5 s at most, so a healthy renderer always reports
 * its real final frame before Rate can open.
 */
export const ROLL_SETTLE_TIMEOUT_MS = 3200

/** Brief lower-third pause on an action landing before the next commanded face. */
export const ROLL_ACTION_ANNOUNCE_MS = 800

/** The lower-third announcement for one intermediate action landing (#6793). */
export interface RollLandingAnnouncement {
  face: number
  kind: DiceSpecialFaceKind
  label: string
  detail: string | null
}

/** Builds the lower-third announcement for an intermediate action landing. */
export function buildLandingAnnouncement(step: RollLandingStep): RollLandingAnnouncement | null {
  if (!step.action) return null
  const detailParts = [diceSpecialFaceTargetLabel(step.action), step.reason].filter(
    (part): part is string => Boolean(part),
  )
  return {
    face: step.face,
    kind: step.action.kind,
    label: diceSpecialFaceLabel(step.action),
    detail: detailParts.length > 0 ? detailParts.join(', ') : null,
  }
}

/**
 * The authoritative landing sequence of the in-flight offer (#6791/#6793).
 * `token` addresses the current step; `stepIndex` walks the commanded faces.
 * The guard stays held across the entire animation, so a second activation
 * can never issue another offer or interrupt the sequence.
 */
export interface PendingRollSequence {
  token: number
  steps: RollLandingStep[]
  stepIndex: number
  response: RollResponse
  snapshot: RollFaceSnapshot
}
