import { useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { threadIssueRoutePath } from '../utils/threadRoutes'
import type { BoundaryEditorTarget, BoundaryIssue, ReadingBoundaryExplanation as Explanation } from '../services/api-reading-boundaries'
import { readingBoundaryEditorHref } from '../utils/boundaryEditorRoutes'
import { readingListReferencesFromBoundary, readingListReferencesFromIssues } from '../utils/readingListReferences'
import { ReadingListReferenceLinks } from './ReadingListReferenceLinks'
import CompactIssueCardTrigger from './CompactIssueCardTrigger'
import type { IssueCard } from '../services/issueCardsApi'

function EditorLink({ editor }: { editor?: BoundaryEditorTarget | null }) {
  const href = editor ? readingBoundaryEditorHref(editor) : null
  return href && editor ? <Link to={href} className="text-[var(--theme-continuity-accent)] underline">Edit {editor.label}</Link> : null
}

/** Existing exact issue deep link remains available independently of actions. */
function IssueLabel({ issue }: { issue: BoundaryIssue }) {
  return <Link
    to={threadIssueRoutePath(issue.thread_id, issue.issue_id)}
    aria-label={`Open ${issue.thread_title} issue #${issue.issue_number}`}
    className="text-[var(--theme-continuity-accent)] underline"
  >{issue.label}{issue.volume_label && !issue.label.includes(issue.volume_label) ? ` · ${issue.volume_label}` : ''}</Link>
}

/** An owned issue gets a covered shared action that fetches only when opened. */
function BoundaryIssueActions({ issue, card, coverPending }: { issue: BoundaryIssue; card?: IssueCard | null; coverPending?: boolean }) {
  const canonicalIssueId = Number.isInteger(issue.issue_id) && issue.issue_id > 0 ? issue.issue_id : null
  if (canonicalIssueId == null) return null
  return <CompactIssueCardTrigger
    issueId={canonicalIssueId}
    card={card}
    coverPending={coverPending}
    threadTitle={issue.thread_title}
    issueNumber={issue.issue_number}
    hideTitle
  />
}

/**
 * An issue absent from a declared batch is still loading while that batch is
 * in flight; once the batch has settled, an absent id is omitted and its
 * "No cover" is final.
 */
function coverPendingFor(
  cardsByIssue: ReadonlyMap<number, IssueCard> | undefined,
  issueId: number,
  coversFromBatch: boolean | undefined,
  coversSettled: boolean | undefined,
): boolean {
  return coversFromBatch === true && coversSettled !== true && !(cardsByIssue?.has(issueId) ?? false)
}

interface Props {
  explanation?: Explanation
  isPending?: boolean
  isError?: boolean
  onRetry?: () => void
  /** Cached owned issues from the owner surface's one bounded batch. */
  cardsByIssue?: ReadonlyMap<number, IssueCard>
  /** This owner loads prerequisite cards in a batch; missing data is not a missing cover. */
  coversFromBatch?: boolean
  /** The owning batch has resolved; ids absent from it are omitted, not pending. */
  coversSettled?: boolean
  /**
   * Legacy availability explanation for deployments where the canonical
   * evaluator is switched off.
   */
  fallback?: ReactNode
  /** Queue-sized presentation: one actionable comic by default, complete reasoning on demand. */
  compact?: boolean
  /**
   * Queue rows already order the reader's comics, so the queue suppresses the
   * shared "Next:" pointer and keeps only blocked-row requirements (#6622).
   */
  showNext?: boolean
  /** Roll result groups the evaluator's answers under reader-facing questions. */
  editorial?: boolean
}

const UNAVAILABLE = <p className="text-sm text-[var(--theme-text-muted)]">Reading boundaries are unavailable.</p>

function CompactReadingRequirements({
  primaryIssue, editor, allRequirements, cardsByIssue, coversFromBatch, coversSettled,
}: {
  primaryIssue: BoundaryIssue
  editor?: BoundaryEditorTarget | null
  allRequirements: ReactNode
  cardsByIssue?: ReadonlyMap<number, IssueCard>
  coversFromBatch?: boolean
  coversSettled?: boolean
}) {
  const [expanded, setExpanded] = useState(false)
  return (
    <>
      <p>Read <IssueLabel issue={primaryIssue} /> first.</p>
      <BoundaryIssueActions issue={primaryIssue} card={cardsByIssue?.get(primaryIssue.issue_id)} coverPending={coverPendingFor(cardsByIssue, primaryIssue.issue_id, coversFromBatch, coversSettled)} />
      <EditorLink editor={editor} />
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((value) => !value)}
        className="min-h-9 text-xs font-semibold text-[var(--theme-continuity-accent)] underline"
      >
        {expanded ? 'Hide' : 'Show'} all reading requirements
      </button>
      {expanded && <div className="mt-2">{allRequirements}</div>}
    </>
  )
}

/** Present the evaluator's result; only current canonical requirements are presented. */
export function ReadingBoundaryExplanation({
  explanation, isPending, isError, onRetry, fallback, compact = false, showNext = true, editorial = false, cardsByIssue, coversFromBatch = false, coversSettled,
}: Props) {
  if (isError) return <div role="alert" className="text-sm text-[var(--theme-error)]"><p>Reading boundaries could not be loaded.</p><button type="button" className="min-h-11 underline" onClick={onRetry}>Retry reading boundaries</button></div>
  if (isPending) return <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading reading boundaries…</p>
  if (!explanation || explanation.state === 'unavailable') return <>{fallback ?? UNAVAILABLE}</>
  const references = readingListReferencesFromBoundary(explanation)
  const blockers = explanation.blockers ?? []
  const blockerReferences = readingListReferencesFromIssues(blockers.flatMap((blocker) => blocker.waiting_on ?? []))
  const primaryBlocker =
    blockers.find((blocker) => blocker.kind === 'strict_order' && (blocker.waiting_on?.length ?? 0) > 0) ??
    blockers.find((blocker) => (blocker.waiting_on?.length ?? 0) > 0)
  const primaryIssue = primaryBlocker?.waiting_on?.[0]
  const allRequirements = blockers.length > 0 ? (
    <ul className="space-y-2" aria-label="Active reading blockers">
      {blockers.map((blocker, index) => (
        <li key={`${blocker.kind}-${index}`}>
          <p>{blocker.reason}</p>
          <ul className="space-y-1" aria-label="Waiting on comics">
            {blocker.waiting_on?.map((issue) => (
              <li key={issue.issue_id}>
                <IssueLabel issue={issue} />
                <BoundaryIssueActions issue={issue} card={cardsByIssue?.get(issue.issue_id)} coverPending={coverPendingFor(cardsByIssue, issue.issue_id, coversFromBatch, coversSettled)} />
              </li>
            ))}
          </ul>
          <EditorLink editor={blocker.editor} />
        </li>
      ))}
    </ul>
  ) : null
  const nextReferences = <ReadingListReferenceLinks references={references} heading="Reading lists for the next comic" label="Reading lists for the next comic" />
  const nextComic = (
    <>
      {showNext && explanation.next && (
        <div>
          <p>Next: <IssueLabel issue={explanation.next.issue} /></p>
          <BoundaryIssueActions issue={explanation.next.issue} card={cardsByIssue?.get(explanation.next.issue.issue_id)} coverPending={coverPendingFor(cardsByIssue, explanation.next.issue.issue_id, coversFromBatch, coversSettled)} />
          <EditorLink editor={explanation.next.editor} />
        </div>
      )}
    </>
  )
  const prerequisiteReferences = <ReadingListReferenceLinks references={blockerReferences} heading="Reading lists for prerequisite comics" label="Reading lists for prerequisite comics" />
  const requirements = (
    <>
      {compact && explanation.state === 'blocked' && primaryIssue ? (
        <CompactReadingRequirements primaryIssue={primaryIssue} editor={primaryBlocker?.editor} allRequirements={allRequirements} cardsByIssue={cardsByIssue} coversFromBatch={coversFromBatch} coversSettled={coversSettled} />
      ) : allRequirements}
    </>
  )
  return (
    <div className="min-w-0 space-y-2 break-words text-sm text-[var(--theme-text-muted)]" data-testid="canonical-reading-boundary">
      {editorial && <h4 className="font-bold">Why now?</h4>}
      <p className={`font-semibold ${explanation.state === 'blocked' ? 'text-[var(--theme-warning)]' : 'text-[var(--theme-text-primary)]'}`}>{explanation.summary}</p>
      {editorial ? (
        <>
          <h4 className="font-bold">Anything to read first?</h4>
          {prerequisiteReferences}
          {requirements}
          {blockers.length === 0 && explanation.state === 'available' && <p>No prerequisites to read first.</p>}
          <h4 className="font-bold">What’s next?</h4>
          {nextReferences}
          {nextComic}
          {!explanation.next && <p>No next comic is listed.</p>}
        </>
      ) : <>{nextReferences}{prerequisiteReferences}{nextComic}{requirements}</>}
    </div>
  )
}
