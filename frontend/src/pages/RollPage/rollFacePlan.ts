import type { DiceFaceArt } from '../../components/diceTypes'
import type { DiceSpecialFace } from '../../components/diceSpecialFaces'
import type { IssueCard } from '../../services/issueCardsApi'
import type { RollFace, RollFacePlan } from '../../services/rollResourcesApi'
import type { RollPoolThread } from '../../types/roll'
import { isNonEmptyString, isNumber } from '../../utils/runtimeChecks'

/**
 * Project the authoritative typed face plan (#6791) onto the renderer's face
 * descriptors (#6792) so every physical face — comic or action — has exactly
 * one entry. Comic faces keep the pool order, so `issue_ids`/`thread_ids`
 * stay the existing consumer contract while action faces carry the typed
 * descriptor the renderer paints. This module never chooses a target, changes
 * eligibility, or draws: it only describes the plan the server committed (#6793).
 */

function planActionTarget(face: RollFace): {
  issueId: number
  threadId: number | null
  reason: string | null
} | null {
  if (!isNumber(face.issue_id) || !Number.isInteger(face.issue_id) || face.issue_id < 0) return null
  return {
    issueId: face.issue_id,
    threadId: isNumber(face.thread_id) && Number.isInteger(face.thread_id) && face.thread_id > 0
      ? face.thread_id
      : null,
    reason: isNonEmptyString(face.reason) ? face.reason : null,
  }
}

/** The typed special-face descriptor for one plan face, or null for a comic face. */
export function diceSpecialFaceFromPlanFace(face: RollFace): DiceSpecialFace | null {
  switch (face.kind) {
    case 'roll_again':
      return { kind: 'roll-again' }
    case 'deep_cut':
    case 'finish_him': {
      const target = planActionTarget(face)
      if (target) {
        return face.kind === 'deep_cut' ? { kind: 'deep-cut', target } : { kind: 'finish-him', target }
      }
      return face.kind === 'deep_cut' ? { kind: 'deep-cut' } : { kind: 'finish-him' }
    }
    default:
      return null
  }
}

/** Number of physical faces that are actions rather than comics. */
export function countActionFaces(plan: RollFacePlan | null | undefined): number {
  if (!plan) return 0
  return plan.faces.reduce((total, face) => (face.kind === 'comic' ? total : total + 1), 0)
}

function identityLabelFor(
  thread: RollPoolThread | undefined,
  card: IssueCard | undefined,
  fallbackIssueId: number | null,
): string {
  const title = card?.thread_title ?? thread?.title
  const issueNumber =
    thread?.issue_number ?? card?.display_issue_number ?? card?.issue_number
    ?? (fallbackIssueId != null ? String(fallbackIssueId) : '?')
  return title ? `${title} #${issueNumber}` : `Issue #${issueNumber}`
}

/**
 * One renderer descriptor per physical face, in plan order. Comic faces map
 * to their exact card/pool identity; action faces carry the typed descriptor
 * (with the already-resolved ranked target when the plan names one). Faces
 * outside the plan are left to the resolver's ordinary `unused` state.
 */
export function diceFaceArtFromPlan(
  plan: RollFacePlan,
  pool: readonly RollPoolThread[],
  cardByIssueId: Map<number, IssueCard>,
): DiceFaceArt[] {
  const threadById = new Map(pool.map((thread) => [thread.id, thread]))
  return plan.faces.map((face) => {
    const action = diceSpecialFaceFromPlanFace(face)
    if (!action) {
      const issueId = isNumber(face.issue_id) && Number.isInteger(face.issue_id) && face.issue_id >= 0
        ? face.issue_id
        : null
      const threadId = isNumber(face.thread_id) && Number.isInteger(face.thread_id) && face.thread_id > 0
        ? face.thread_id
        : null
      const card = issueId != null ? cardByIssueId.get(issueId) : undefined
      const thread = threadId != null ? threadById.get(threadId) : undefined
      return {
        face: face.number,
        issueId,
        threadId,
        coverUrl: card?.cover_image_url ?? null,
        identityLabel: identityLabelFor(thread, card, issueId),
        action: null,
      }
    }
    // A ranked action may name the exact comic already on the die; the
    // renderer only presents that target, it never picks one itself.
    const target = 'target' in action ? action.target ?? null : null
    const targetThreadId = target?.threadId ?? null
    const targetIssueId = target?.issueId ?? null
    const card = targetIssueId != null ? cardByIssueId.get(targetIssueId) : undefined
    const thread = targetThreadId != null ? threadById.get(targetThreadId) : undefined
    return {
      face: face.number,
      issueId: targetIssueId,
      threadId: targetThreadId,
      coverUrl: null,
      identityLabel: target
        ? identityLabelFor(thread, card, targetIssueId)
        : undefined,
      action,
    }
  })
}
