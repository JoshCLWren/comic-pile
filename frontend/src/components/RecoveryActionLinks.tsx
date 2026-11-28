import { Link } from 'react-router-dom'
import { threadIssueRoutePath } from '../utils/threadRoutes'
import { readingBoundaryEditorHref } from './ReadingBoundaryExplanation'

/**
 * Cross-surface recovery deep links (#4657).
 *
 * A reader who hits a reading-order, mapping, numbering, duplicate, bulk or
 * prerequisite problem must be able to reach the control that fixes it from
 * the surface where the problem shows up. This module deliberately owns only
 * the *routing* to those already-delivered controls: it never opens a second
 * dialog, forks a mapping/alias/undo workflow, or reorders anything. The
 * destination surfaces mount the shared controls (#4445/#4450/#4652-#4656),
 * so following a link keeps the exact issue in focus and preserves intent.
 *
 * Labels are human-readable and never expose a raw backend id. The id lives
 * only in the URL, as it does for every other canonical issue deep link.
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

const ORDER_REASON_PATTERN = /strict order|wait for previous|reading constraint cycle|no available unread issue/i
const PREREQUISITE_REASON_PATTERN = /prerequisite/i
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

  // The exact named prerequisite from the engine is the first actionable
  // target; a prerequisite blocker takes precedence over generic order help.
  const prerequisite = blockers.find((blocker) => blocker.issueId != null && blocker.issueId > 0)
  const hasPrerequisiteReason = reasons.some(
    (reason) => recoveryActionForReason(reason) === 'edit-blocked-prerequisite',
  )
  if (prerequisite || hasPrerequisiteReason) {
    // Reuse the canonical server-editor route: a prerequisite is edited on
    // its owning Thread with the dependency panel opened, not on a new page.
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

  const orderReason = reasons.find(
    (reason) => recoveryActionForReason(reason) === 'review-reading-order',
  )
  if (orderReason || blockers.length > 0) {
    // Reuse the canonical Reading List editor route so the reviewed,
    // reversible order controls are the ones the reader actually reaches.
    const editorTarget = ctx.listId && ctx.listId > 0
      ? readingBoundaryEditorHref({
          kind: 'reading_list',
          label: RECOVERY_LABELS['review-reading-order'],
          list_id: ctx.listId,
          thread_id: ctx.threadId,
          issue_id: ctx.issueId,
        })
      : null
    links.push(link('review-reading-order', editorTarget ?? issueTarget(ctx)))
  }

  const mappingState = (ctx.mappingState ?? '').trim().toLowerCase()
  if (mappingState !== '' && !ctx.hasConfirmedIdentity && UNMAPPED_STATES.has(mappingState)) {
    links.push(link('map-exact-issue', issueTarget(ctx)))
  }

  const authored = ctx.authoredIssueNumber?.trim() ?? ''
  const provider = ctx.providerIssueNumber?.trim() ?? ''
  const alias = ctx.issueNumberAlias?.trim() ?? ''
  const hasNumberConflict =
    (alias !== '' && authored !== '' && alias.toLowerCase() !== authored.toLowerCase()) ||
    (provider !== '' && authored !== '' && provider.toLowerCase() !== authored.toLowerCase())
  if (hasNumberConflict) {
    links.push(link('fix-number-alias', issueTarget(ctx)))
  }

  if (ctx.duplicateAdvisory) {
    links.push(link('resolve-duplicate', '/duplicate-reconciliation'))
  }

  if (ctx.undoAvailable) {
    links.push(link('undo-bulk-action', '/history'))
  }

  return links.filter((candidate, index, all) =>
    all.findIndex((other) => other.kind === candidate.kind) === index,
  )
}

/** Render one existing-control deep link with the shared semantic vocabulary. */
export function RecoveryActionLink({ link }: { link: RecoveryLink }) {
  return (
    <Link
      to={link.to}
      data-testid={link.testId}
      data-recovery-kind={link.kind}
      className="text-[var(--theme-continuity-accent)] underline hover:text-[var(--theme-text-primary)]"
    >
      {link.label}
    </Link>
  )
}

/** Render all links relevant to a problem row, suitable for dense list rows. */
export function RecoveryActionLinks({ links }: { links: readonly RecoveryLink[] }) {
  if (links.length === 0) return null
  return (
    <ul className="mt-1 flex flex-wrap gap-x-3 gap-y-1" aria-label="Recovery actions">
      {links.map((item) => (
        <li key={item.kind} className="text-xs">
          <RecoveryActionLink link={item} />
        </li>
      ))}
    </ul>
  )
}

export default RecoveryActionLinks
