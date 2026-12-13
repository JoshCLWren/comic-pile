import { readingBoundaryEditorHref } from './boundaryEditorRoutes'
import { threadIssueRoutePath } from './threadRoutes'
import type {
  BoundaryIssue,
  ReadingBoundaryBlocker,
  ReadingBoundaryExplanation,
} from '../services/api-reading-boundaries'
import type { IssueCard } from '../services/issueCardsApi'

/**
 * Cross-surface recovery deep links (#4657).
 *
 * A reader who hits a reading-order, mapping, numbering, duplicate, bulk or
 * prerequisite problem must be able to reach the control that fixes it from
 * the surface where the problem shows up. This module owns only the *routing*
 * to already-delivered controls: it never opens a second dialog, forks a
 * mapping/alias/undo workflow, or reorders anything. The destination surfaces
 * mount the shared controls (#4445/#4450/#4652-#4656).
 *
 * Labels are human-readable and never expose a raw backend id; ids live only
 * in the URL, as they do for every other canonical issue deep link.
 */
export type RecoveryKind =
  | 'review-reading-order'
  | 'map-exact-issue'
  | 'fix-number-alias'
  | 'resolve-duplicate'
  | 'undo-bulk-action'
  | 'edit-blocked-prerequisite'

export interface RecoveryLink {
  kind: RecoveryKind
  label: string
  to: string
  testId: string
}

export interface RecoveryBlocker {
  label: string
  threadId: number
  issueId?: number | null
  /** Reading List that owns an order/hold blocker, when supplied by the engine. */
  listId?: number | null
}

export interface RecoveryContext {
  /** Owning Reading List, when the problem came from a list reader. */
  listId?: number | null
  threadId: number
  issueId: number
  mappingState?: string | null
  hasConfirmedIdentity?: boolean
  issueNumberAlias?: string | null
  providerIssueNumber?: string | null
  authoredIssueNumber?: string | null
  blockers?: readonly RecoveryBlocker[]
  reasons?: readonly string[]
  undoAvailable?: boolean
  duplicateAdvisory?: boolean
}

// Server-generated labels start with these origins. Anchor the match so a
// user-controlled List or series name containing "prerequisite" cannot change
// which editor a strict-order blocker opens.
const ORDER_REASON_PATTERN = /^(?:strict order|hold|wait for previous|after previous|(?:reading constraint|dependency) cycle)\b/i
const PREREQUISITE_REASON_PATTERN = /^(?:reader|converted) prerequisite\b/i
const UNMAPPED_STATES = new Set(['unmapped', 'candidate', 'provisional'])

/** Human-readable name for each existing control, keyed by recovery kind. */
export const RECOVERY_LABELS: Readonly<Record<RecoveryKind, string>> = {
  'review-reading-order': 'Review reading order',
  'map-exact-issue': 'Map exact issue',
  'fix-number-alias': 'Compare issue numbers',
  'resolve-duplicate': 'Resolve duplicate',
  'undo-bulk-action': 'Undo last bulk action',
  'edit-blocked-prerequisite': 'Edit blocked prerequisite',
}

/**
 * Classify one raw blocker reason from the Reading List engine into the named
 * recovery control that resolves it. Unknown reasons produce no link rather
 * than a misleading one.
 */
export function recoveryActionForReason(reason: string): RecoveryKind | null {
  if (PREREQUISITE_REASON_PATTERN.test(reason)) return 'edit-blocked-prerequisite'
  if (ORDER_REASON_PATTERN.test(reason)) return 'review-reading-order'
  if (/duplicate/i.test(reason)) return 'resolve-duplicate'
  if (/number alias|story number|overall number|numbering/i.test(reason)) return 'fix-number-alias'
  if (/not mapped|missing mapping|identity/i.test(reason)) return 'map-exact-issue'
  if (/bulk|accidental|undo/i.test(reason)) return 'undo-bulk-action'
  return null
}

function link(kind: RecoveryKind, to: string): RecoveryLink {
  return { kind, label: RECOVERY_LABELS[kind], to, testId: `recovery-${kind}` }
}

function issueTarget(ctx: RecoveryContext): string {
  return threadIssueRoutePath(ctx.threadId, ctx.issueId)
}

/**
 * Derive the set of recovery links relevant to one problem row, in a stable,
 * deterministic order. At most one link per kind is emitted and every target
 * is an existing in-app surface — never a provider URL or a raw id in copy.
 */
export function readingRecoveryLinks(ctx: RecoveryContext): RecoveryLink[] {
  const links: RecoveryLink[] = []
  const reasons = ctx.reasons ?? []
  const blockers = ctx.blockers ?? []
  const blockerKinds = blockers.map((blocker) => recoveryActionForReason(blocker.label))
  const reasonKinds = new Set(reasons.map(recoveryActionForReason))

  // The exact named prerequisite from the engine is the first actionable
  // target. A strict-order, hold or cycle dependency is not a prerequisite
  // merely because the engine included an issue id for it.
  const prerequisite = blockers.find(
    (blocker, index) => blocker.threadId > 0 && blockerKinds[index] === 'edit-blocked-prerequisite',
  )
  const hasPrerequisiteReason =
    blockerKinds.includes('edit-blocked-prerequisite') ||
    reasons.some((reason) => recoveryActionForReason(reason) === 'edit-blocked-prerequisite')
  if (prerequisite || hasPrerequisiteReason) {
    const editorTarget = prerequisite
      ? readingBoundaryEditorHref({
          kind: 'prerequisite',
          label: RECOVERY_LABELS['edit-blocked-prerequisite'],
          thread_id: prerequisite.threadId,
          issue_id: prerequisite.issueId,
        })
      : null
    links.push(link('edit-blocked-prerequisite', editorTarget ?? issueTarget(ctx)))
  }

  const hasOrderReason =
    blockerKinds.includes('review-reading-order') ||
    reasons.some((reason) => recoveryActionForReason(reason) === 'review-reading-order')
  if (hasOrderReason) {
    const owningList = blockers.find(
      (blocker, index) =>
        blockerKinds[index] === 'review-reading-order' &&
        blocker.listId != null &&
        blocker.listId > 0,
    )
    const targetListId = owningList?.listId ?? ctx.listId
    const editorTarget = targetListId && targetListId > 0
      ? readingBoundaryEditorHref({
          kind: 'reading_list',
          label: RECOVERY_LABELS['review-reading-order'],
          list_id: targetListId,
          thread_id: ctx.threadId,
          issue_id: ctx.issueId,
        })
      : null
    links.push(link('review-reading-order', editorTarget ?? issueTarget(ctx)))
  }

  const mappingState = (ctx.mappingState ?? '').trim().toLowerCase()
  const unconfirmedMapping = reasonKinds.has('map-exact-issue')
  if (
    unconfirmedMapping ||
    (mappingState !== '' && !ctx.hasConfirmedIdentity && UNMAPPED_STATES.has(mappingState))
  ) {
    links.push(link('map-exact-issue', issueTarget(ctx)))
  }

  const authored = ctx.authoredIssueNumber?.trim() ?? ''
  const provider = ctx.providerIssueNumber?.trim() ?? ''
  const alias = ctx.issueNumberAlias?.trim() ?? ''
  const hasNumberConflict =
    (alias !== '' && authored !== '' && alias.toLowerCase() !== authored.toLowerCase()) ||
    (provider !== '' && authored !== '' && provider.toLowerCase() !== authored.toLowerCase())
  if (hasNumberConflict || reasonKinds.has('fix-number-alias')) {
    links.push(link('fix-number-alias', issueTarget(ctx)))
  }

  if (ctx.duplicateAdvisory || reasonKinds.has('resolve-duplicate')) {
    links.push(link('resolve-duplicate', '/duplicate-reconciliation'))
  }

  if (ctx.undoAvailable || reasonKinds.has('undo-bulk-action')) {
    links.push(link('undo-bulk-action', '/history'))
  }

  return links.filter((candidate, index, all) =>
    all.findIndex((other) => other.kind === candidate.kind) === index,
  )
}

/**
 * The one issue a blocked row must resolve first: the projected next issue
 * when it carries a usable canonical id, otherwise the first waiting-on issue
 * that does. Queue and Thread both batch a card for exactly this id, so the
 * surfaces stay on one bounded request instead of one request per row.
 *
 * @param boundary - Canonical boundary projection for one thread, if any.
 * @returns The recovery issue, or null when the row is not blocked on one.
 */
export function boundaryRecoveryIssue(
  boundary: ReadingBoundaryExplanation | null | undefined,
): BoundaryIssue | null {
  if (!boundary || boundary.state !== 'blocked') return null
  const nextIssue = boundary.next?.issue
  if (nextIssue != null && Number.isInteger(nextIssue.issue_id) && nextIssue.issue_id > 0) {
    return nextIssue
  }
  const waitingIssue = boundary.blockers
    .flatMap((blocker) => blocker.waiting_on ?? [])
    .find((issue) => Number.isInteger(issue.issue_id) && issue.issue_id > 0)
  return waitingIssue ?? null
}

/**
 * The Reading List that actually owns one blocker.
 *
 * The server's editor descriptor is authoritative: when an issue belongs to
 * several lists, the first membership is not necessarily the one enforcing the
 * gate. Falling back to the first membership must never send the reader to a
 * different list (#6629).
 */
export function readingListIdForBlocker(
  blocker: ReadingBoundaryBlocker,
  issue: BoundaryIssue,
): number | null {
  const editor = blocker.editor
  if (
    editor?.kind === 'reading_list' &&
    editor.list_id != null &&
    Number.isSafeInteger(editor.list_id) &&
    editor.list_id > 0
  ) {
    return editor.list_id
  }
  // Only a single routable membership can be attributed without the server's
  // editor descriptor; with several, any pick could name a list that does not
  // own the gate, so the caller gets no list link instead.
  const memberships = (issue.reading_lists ?? []).filter(
    (list) => Number.isSafeInteger(list.list_id) && list.list_id > 0,
  )
  return memberships.length === 1 ? memberships[0].list_id : null
}

/**
 * Derive the recovery links for one blocked row from its canonical boundary
 * plus the issue card the surface already batched for it. Both the Queue row
 * and the Thread next-issue panel call this, so a reader sees the same named
 * links and destinations the Reading List reader renders; an unknown blocker
 * reason still yields no link.
 *
 * @param boundary - Canonical boundary projection for one thread, if any.
 * @param cardsByIssue - Batched cards indexed by issue id.
 * @returns The deduplicated links for that row, possibly empty.
 */
export function boundaryRecoveryLinks(
  boundary: ReadingBoundaryExplanation | null | undefined,
  cardsByIssue: ReadonlyMap<number, IssueCard>,
): RecoveryLink[] {
  const recoveryIssue = boundaryRecoveryIssue(boundary)
  if (recoveryIssue == null || boundary == null) return []
  const card = cardsByIssue.get(recoveryIssue.issue_id)
  const blockers = boundary.blockers ?? []
  return readingRecoveryLinks({
    threadId: recoveryIssue.thread_id,
    issueId: recoveryIssue.issue_id,
    authoredIssueNumber: recoveryIssue.issue_number,
    mappingState: card?.mapping_state,
    hasConfirmedIdentity: card?.has_confirmed_identity,
    issueNumberAlias: card?.issue_number_alias,
    providerIssueNumber: card?.provider_issue_number,
    reasons: blockers.map((blocker) => blocker.reason),
    blockers: blockers.flatMap((blocker) =>
      (blocker.waiting_on ?? []).map((issue) => ({
        label: blocker.reason,
        threadId: issue.thread_id,
        issueId: issue.issue_id,
        listId: readingListIdForBlocker(blocker, issue),
      })),
    ),
  })
}
