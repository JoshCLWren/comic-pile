import {
  resolveDiceFaceArt,
  type ResolvedDiceFaceArt,
} from '../../components/diceFaceArt'
import type { DiceFaceArt } from '../../components/diceTypes'
import type { DiceSpecialFace } from '../../components/diceSpecialFaces'
import { isNonEmptyString, isNumber } from '../../utils/runtimeChecks'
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
  title?: string | null
  issue_number?: string | null
  face_landings?: number[] | null
  resolving_face?: number | null
  direct_face?: number | null
  result_view?: { cover_url?: string | null; series_title?: string | null; issue_number?: string | null } | null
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
 * maps to the returned identity; otherwise the exact identity wins, so a
 * reordered, refreshed or stale pool can never retarget the animation to a
 * comic that was not the returned winner. When an identity is supplied and no
 * face matches it exactly, the sequence fails safe (`null`): the numeric
 * result never settles (and rates) a face that matches neither identifier.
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
  // Fail safe: when the response supplies an identity, only an exact match may
  // settle. The numeric result is the die position, not the comic identity, so
  // it must never decide the face after identity matching failed: that would
  // settle and rate a face matching neither identifier. A response with no
  // identity at all keeps the legacy numeric path.
  if (resolving == null && !hasIdentity && isPositiveInteger(response.result)) {
    resolving = usableFace(snapshot, response.result)
  }
  if (resolving == null) return null

  const landings: number[] = []
  const raw = Array.isArray(response.face_landings) ? response.face_landings : []
  // The server's list ends on its own resolving face, numbered for the die after
  // the snooze. That stop is the winner, added below on the face shown here.
  const intermediate = raw.length > 0 && raw[raw.length - 1] === response.resolving_face
    ? raw.slice(0, -1)
    : raw
  for (const value of intermediate.slice(0, MAX_ANIMATED_LANDINGS)) {
    if (usableFace(snapshot, value) != null && value !== resolving.face) {
      landings.push(value)
    }
  }
  const orderedFaces = [...landings, resolving.face]
  const steps = orderedFaces.map((face, index) =>
    stepFromFace(snapshot, face, index === orderedFaces.length - 1),
  )

  // Only an explicitly named direct face counts. Falling back to the numeric
  // result would present a die position as the final comic's face when the
  // identity-matched landing is a different face (or an action target).
  const directFace = isPositiveInteger(response.direct_face) ? response.direct_face : null

  return {
    steps,
    resolvingFace: resolving.face,
    directFace: directFace != null && directFace <= getDiceFaceCount(snapshot.sides) ? directFace : null,
  }
}

/** The reader-facing identity of the comic the server saved for an offer. */
function responseIdentityLabel(response: RollOfferSequence): string | null {
  const title = isNonEmptyString(response.title) ? response.title : response.result_view?.series_title
  if (!isNonEmptyString(title)) return null
  const issueNumber = response.issue_number ?? response.result_view?.issue_number ?? null
  return issueNumber ? `${title} #${issueNumber}` : title
}

/**
 * Replace the resolving face with the comic the server saved (#8106). A stale
 * pre-command mapping can put another comic on that physical face; the result
 * shown as rolled must still be the response's comic and cover.
 */
function withAuthoritativeRerollFace(
  faces: readonly DiceFaceArt[] | null | undefined,
  response: RollOfferSequence,
  face: number,
): DiceFaceArt[] | null {
  if (faces == null || !isPositiveInteger(face)) return null
  const authoritative: DiceFaceArt = {
    face,
    issueId: response.issue_id ?? null,
    threadId: response.thread_id ?? null,
    coverUrl: response.result_view?.cover_url ?? null,
    identityLabel: responseIdentityLabel(response) ?? undefined,
    action: null,
  }
  return [...faces.filter((entry) => entry.face !== face), authoritative]
}

/**
 * Last-resort landing for a committed Roll Again (#7387). A reroll steps the
 * die on the server and may expose faces the pre-command mapping never had.
 * The normal path rebuilds the snapshot from the committed plan before calling
 * `resolveRollLandingSequence`; if a partially refreshed card batch still
 * cannot name the returned identity, the die's own result remains the physical
 * face it landed on. One bounded settle on the committed die preserves the
 * required bounce/tumble instead of silently skipping to Rate. The winner is
 * always the authoritative response, never this numeric face. A plain Roll
 * never uses this path: it fails safe instead.
 */
function resolveCommittedRerollLanding(
  snapshot: RollFaceSnapshot,
  response: RollOfferSequence,
): RollLandingSequence | null {
  const count = getDiceFaceCount(snapshot.sides)
  const face = isPositiveInteger(response.resolving_face)
    ? Math.min(response.resolving_face, count)
    : isPositiveInteger(response.result)
      ? Math.min(response.result, count)
      : null
  if (face == null) return null
  const step = stepFromFace(snapshot, face, true)
  const label = responseIdentityLabel(response)
  return {
    // The fallback never lets a stale face's identity, action or cover speak
    // for the server's response (#8106).
    steps: [{
      ...step,
      action: null,
      threadId: response.thread_id ?? step.threadId,
      issueId: response.issue_id ?? step.issueId,
      identityLabel: label ?? step.identityLabel,
    }],
    resolvingFace: face,
    directFace: isPositiveInteger(response.direct_face)
      ? Math.min(response.direct_face, count)
      : null,
  }
}

/**
 * Resolve the face the renderer must settle on. Identity wins over the numeric
 * result: the pool may have been reordered or partially refreshed between the
 * command and its response. When the response supplies an identity, only an
 * exact match resolves; otherwise the legacy numeric result is used only when
 * it addresses an occupied snapshot face. A stale result that no longer maps
 * to a real comic never becomes a fabricated eligibility or a random winner.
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

/** The eligible read follows the reveal. Never display the already passed comic on that intermediate die. */
export function withoutSnoozedSeries(
  faces: readonly DiceFaceArt[] | null, snoozedId: number | null | undefined,
): readonly DiceFaceArt[] | null {
  if (snoozedId == null || faces == null) return faces
  return faces.filter(face => face.threadId !== snoozedId &&
    !(face.action && 'target' in face.action && face.action.target?.threadId === snoozedId))
}

/** Freeze the identity before the new offer replaces both the die and the pending pick. */
export function passedComicLabel(
  faces: readonly DiceFaceArt[] | null,
  passedId: number | undefined,
  previous: { id: number; title: string; issue_number?: string | null } | null,
): string {
  if (passedId == null) return 'Series'
  const face = faces?.find(entry => !entry.action && entry.threadId === passedId)
  if (face?.identityLabel) return face.identityLabel
  if (previous?.id !== passedId) return 'Series'
  return previous.title + (previous.issue_number != null ? ` #${previous.issue_number}` : '')
}

/**
 * Resolve a Roll Again landing. When the captured mapping cannot present the
 * response, put the server's saved comic on the resolving face before the die
 * lands, because another comic can sit on that face (#8106).
 */
export function resolveRerollLanding<P extends { faceArt: readonly DiceFaceArt[] | null | undefined; sides: number }>(
  presentation: P,
  snapshot: RollFaceSnapshot,
  response: RollOfferSequence,
) {
  const sequence = resolveRollLandingSequence(snapshot, response)
  if (sequence != null) return { presentation, snapshot, sequence }
  const fallback = resolveCommittedRerollLanding(snapshot, response)
  const faceArt = fallback && withAuthoritativeRerollFace(presentation.faceArt, response, fallback.resolvingFace)
  if (faceArt == null) return { presentation, snapshot, sequence: fallback }
  const rebuilt = snapshotRollFaces(faceArt, presentation.sides)
  return {
    presentation: { ...presentation, faceArt },
    snapshot: rebuilt,
    sequence: resolveCommittedRerollLanding(rebuilt, response),
  }
}
