import { readingBoundaryEditorHref } from './boundaryEditorRoutes'
import { threadIssueRoutePath } from './threadRoutes'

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
  'fix-number-alias': 'Fix number alias',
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
