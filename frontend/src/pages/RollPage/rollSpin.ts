import {
  resolveDiceFaceArt,
  type ResolvedDiceFaceArt,
} from '../../components/diceFaceArt'
import type { DiceFaceArt } from '../../components/diceTypes'
import type { DiceSpecialFace } from '../../components/diceSpecialFaces'
import { isNumber } from '../../utils/runtimeChecks'
import { getDiceFaceCount } from '../../components/diceFaceArt'

/** The response fields B3 needs; nullable to cover rejected/recovered offers. */
export interface RollOfferIdentity {
  thread_id: number | null
  issue_id: number | null
  result: number | undefined | null
}

/**
 * The authoritative landing sequence fields (#6791). Optional because older
 * callers (unsnooze-shaped responses, recovered selections) predate them.
 */
export interface RollOfferSequence extends RollOfferIdentity {
  face_landings?: number[] | null
  resolving_face?: number | null
  direct_face?: number | null
}

/**
 * B3 owns only the motion around a Roll offer. The winner itself is always the
 * authoritative response; this module snapshots the exact face mapping at
 * command time so a pool refresh, a partial pool or a recovered offer cannot
 * silently retarget the spin to a different comic (#6046).
 */
export interface RollFaceSnapshot {
  sides: number
  faces: ResolvedDiceFaceArt[]
}

export interface RollSettleIdentity {
  face: number
  issueId: number | null
  threadId: number | null
  identityLabel: string | null
}

/** Freeze the one-based face -> exact issue mapping at the moment of the command. */
export function snapshotRollFaces(
  faceArt: readonly DiceFaceArt[] | null | undefined,
  sides: number,
): RollFaceSnapshot {
  return {
    sides,
    faces: resolveDiceFaceArt(faceArt, sides),
  }
}

function isPositiveInteger(value: number | null | undefined): value is number {
  return isNumber(value) && Number.isInteger(value) && value > 0
}

function isIssueId(value: number | null | undefined): value is number {
  return isNumber(value) && Number.isInteger(value) && value >= 0
}

/**
 * Resolve the face the renderer must settle on. Identity wins over the numeric
 * result: the pool may have been reordered or partially refreshed between the
 * command and its response. A result is only used when it addresses an
 * occupied snapshot face; a stale result that no longer maps to a real comic
 * never becomes a fabricated eligibility or a random winner.
 */
export function resolveRollWinningFace(
  snapshot: RollFaceSnapshot,
  response: RollOfferIdentity | null | undefined,
): number | null {
  if (response == null) return null

  if (isPositiveInteger(response.thread_id)) {
    const byThread = snapshot.faces.find((face) => face.threadId === response.thread_id)
    if (byThread) return byThread.face
  }
  if (isIssueId(response.issue_id)) {
    const byIssue = snapshot.faces.find((face) => face.issueId === response.issue_id)
    if (byIssue) return byIssue.face
  }

  if (!isPositiveInteger(response.result)) return null
  if (response.result > getDiceFaceCount(snapshot.sides)) return null
  const byResult = snapshot.faces.find((face) => face.face === response.result)
  if (!byResult) return null
  if (byResult.state === 'unused') return null
  return byResult.face
}

/** Exact identity exposed with the settle signal for the Rate handoff (#6031). */
export function getRollSettleIdentity(
  snapshot: RollFaceSnapshot,
  face: number,
): RollSettleIdentity {
  const resolved = snapshot.faces.find((entry) => entry.face === face)
  return {
    face,
    issueId: resolved?.issueId ?? null,
    threadId: resolved?.threadId ?? null,
    identityLabel: resolved?.identityLabel ?? null,
  }
}

/** Bounded presentation face; never a random draw and never an unmapped face claim. */
export function getRollDisplayFace(face: number | null, sides: number): number {
  if (!isPositiveInteger(face)) return 1
  return Math.min(face, getDiceFaceCount(sides))
}
