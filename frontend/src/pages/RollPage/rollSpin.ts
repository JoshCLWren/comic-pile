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

/** One commanded animation step: settle on this face, then look at what it does. */
export interface RollLandingStep {
  /** One-based physical face to settle on. */
  face: number
  /** The typed action occupying this face in the command-time snapshot, if any. */
  action: DiceSpecialFace | null
  /** True only for the last step, which reveals the final comic. */
  isResolving: boolean
  issueId: number | null
  threadId: number | null
  identityLabel: string | null
  /** Ranked-action reason, when the resolving face is a Deep Cut/Finish Him face. */
  reason: string | null
}

/** The authoritative landing sequence of one offer (#6791). */
export interface RollLandingSequence {
  /** Every commanded face in order; the last step is always the resolving one. */
  steps: RollLandingStep[]
  /** One-based face that resolved the offer. */
  resolvingFace: number
  /** One-based direct comic face of the final comic, when the response names it. */
  directFace: number | null
}

/**
 * Defensive bound on animated landings. The server caps visible landings at
 * its own bound; a malformed response can never drive an unbounded animation.
 */
const MAX_ANIMATED_LANDINGS = 8

function faceAt(snapshot: RollFaceSnapshot, face: number): ResolvedDiceFaceArt | null {
  if (!isPositiveInteger(face) || face > getDiceFaceCount(snapshot.sides)) return null
  return snapshot.faces[face - 1] ?? null
}

function usableFace(snapshot: RollFaceSnapshot, face: number): ResolvedDiceFaceArt | null {
  const resolved = faceAt(snapshot, face)
  // A face the command-time plan never mapped stays blank: stale or changed
  // composition must never animate to a fabricated face.
  if (!resolved || resolved.state === 'unused') return null
  return resolved
}

/** The exact comic identity one face resolves to, for identity matching. */
export interface RollFaceIdentity {
  issueId: number | null
  threadId: number | null
}

/** The comic a face resolves to (direct or ranked-action target), for identity matching. */
function faceResolvesTo(face: ResolvedDiceFaceArt): RollFaceIdentity {
  if (face.state === 'action' && face.action && 'target' in face.action) {
    const target = face.action.target
    return {
      issueId: target?.issueId ?? null,
      threadId: target?.threadId ?? null,
    }
  }
  return { issueId: face.issueId ?? null, threadId: face.threadId ?? null }
}

/**
 * Exact identity match (#6793): every supplied identifier must match the face.
 * Matching only the thread (same series, different issue) or only the issue
 * must never accept a face whose comic differs from the rated landing.
 */
function faceMatchesIdentity(
  face: ResolvedDiceFaceArt,
  threadId: number | null | undefined,
  issueId: number | null | undefined,
): boolean {
  const resolves = faceResolvesTo(face)
  const hasThread = isPositiveInteger(threadId)
  const hasIssue = isIssueId(issueId)
  if (!hasThread && !hasIssue) return false
  if (hasThread && resolves.threadId !== threadId) return false
  if (hasIssue && resolves.issueId !== issueId) return false
  return true
}

/**
 * True when both identifiers are supplied and the face matches exactly one of
 * them: the face is demonstrably a different comic than the rated landing
 * (same thread/different issue or vice versa), so the numeric-result fallback
 * must not settle on it either.
 */
function facePartiallyMatchesIdentity(
  face: ResolvedDiceFaceArt,
  threadId: number | null | undefined,
  issueId: number | null | undefined,
): boolean {
  if (!isPositiveInteger(threadId) || !isIssueId(issueId)) return false
  const resolves = faceResolvesTo(face)
  return (resolves.threadId === threadId) !== (resolves.issueId === issueId)
}

function stepFromFace(
  snapshot: RollFaceSnapshot,
  face: number,
  isResolving: boolean,
): RollLandingStep {
  const resolved = usableFace(snapshot, face) ?? faceAt(snapshot, face)
  const resolves = resolved ? faceResolvesTo(resolved) : { issueId: null, threadId: null }
  return {
    face,
    action: resolved?.action ?? null,
    isResolving,
    issueId: resolves.issueId,
    threadId: resolves.threadId,
    identityLabel: resolved?.identityLabel ?? null,
    reason:
      resolved?.action && 'target' in resolved.action ? (resolved.action.target?.reason ?? null) : null,
  }
}

/**
 * Resolve the full authoritative landing sequence of one offer against the
 * command-time snapshot (#6793). The server's `resolving_face` wins when it
 * maps to the returned identity; otherwise identity wins over the numeric
 * result exactly as before, so a reordered, refreshed or stale pool can never
 * retarget the animation to a comic that was not the returned winner.
 * Landings that no longer map to a real face are dropped (never a blank
 * face); the resolving face is always the final commanded step.
 */
export function resolveRollLandingSequence(
  snapshot: RollFaceSnapshot,
  response: RollOfferSequence | null | undefined,
): RollLandingSequence | null {
  if (response == null) return null

  const hasIdentity = isPositiveInteger(response.thread_id) || isIssueId(response.issue_id)
  let resolving: ResolvedDiceFaceArt | null = null
  if (isPositiveInteger(response.resolving_face)) {
    const candidate = usableFace(snapshot, response.resolving_face)
    if (candidate && (!hasIdentity || faceMatchesIdentity(candidate, response.thread_id, response.issue_id))) {
      resolving = candidate
    }
  }
  if (resolving == null && hasIdentity) {
    resolving =
      snapshot.faces.find(
        (face) => face.state !== 'unused' && faceMatchesIdentity(face, response.thread_id, response.issue_id),
      ) ?? null
  }
  if (resolving == null && isPositiveInteger(response.result)) {
    const resultFace = usableFace(snapshot, response.result)
    // Fail safe: a result face that matches only one supplied identifier is a
    // different comic than the rated landing; never settle (and rate) on it.
    if (resultFace && !facePartiallyMatchesIdentity(resultFace, response.thread_id, response.issue_id)) {
      resolving = resultFace
    }
  }
  if (resolving == null) return null

  const landings: number[] = []
  const raw = Array.isArray(response.face_landings) ? response.face_landings : []
  for (const value of raw.slice(0, MAX_ANIMATED_LANDINGS)) {
    if (usableFace(snapshot, value) != null && value !== resolving.face) {
      landings.push(value)
    }
  }
  const orderedFaces = [...landings, resolving.face]
  const steps = orderedFaces.map((face, index) =>
    stepFromFace(snapshot, face, index === orderedFaces.length - 1),
  )

  const directFace = isPositiveInteger(response.direct_face)
    ? response.direct_face
    : isPositiveInteger(response.result)
      ? response.result
      : null

  return {
    steps,
    resolvingFace: resolving.face,
    directFace: directFace != null && directFace <= getDiceFaceCount(snapshot.sides) ? directFace : null,
  }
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
  response: RollOfferSequence | null | undefined,
): number | null {
  return resolveRollLandingSequence(snapshot, response)?.resolvingFace ?? null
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
