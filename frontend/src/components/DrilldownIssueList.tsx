import { useId, useState } from 'react'
import { Link } from 'react-router-dom'
import { threadIssueRoutePath } from '../utils/threadRoutes'
import type { CreatorMetricIssue } from '../types/index'
import CompactIssueCardTrigger from './CompactIssueCardTrigger'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import type { IssueCard } from '../services/issueCardsApi'

interface DrilldownIssueListProps {
  issues: CreatorMetricIssue[]
}

/**
 * One issue row in a creator metric drilldown (#8278).
 *
 * The shared covered trigger owns cover, identity, read state and rating.
 * Secondary host evidence (creator roles, rating source, exclusion reason)
 * stays behind a per-row Details disclosure so a long credit list never
 * squeezes the compact card or duplicates its status/rating chips.
 */
function DrilldownIssueRow({ issue, card }: { issue: CreatorMetricIssue; card?: IssueCard | null }) {
  const [detailsOpen, setDetailsOpen] = useState(false)
  const detailsId = useId()
  const hasRoles = issue.creator_roles.length > 0
  const hasRatingSource = Boolean(issue.effective_rating_source)
  const hasExclusionReason = Boolean(issue.exclusion_reason)
  const hasDetails = hasRoles || hasRatingSource || hasExclusionReason

  return (
    <div
      className="surface-panel min-w-0 rounded-lg border p-2"
      style={{ borderColor: 'var(--theme-border)' }}
    >
      <div className="flex min-w-0 items-start gap-2">
        <div className="min-w-0 flex-1 space-y-1">
          <CompactIssueCardTrigger
            issueId={issue.issue_id}
            card={card}
            threadTitle={issue.thread_title}
            issueNumber={issue.issue_number}
            status={issue.status === 'read' ? 'read' : 'unread'}
            rating={issue.effective_rating}
          />
          <Link
            to={threadIssueRoutePath(issue.thread_id, issue.issue_id)}
            className="inline-flex min-h-11 items-center text-xs underline text-[var(--theme-text-muted)]"
          >Open issue</Link>
        </div>
        {hasDetails && (
          <button
            type="button"
            onClick={() => setDetailsOpen((open) => !open)}
            aria-expanded={detailsOpen}
            // The details region mounts only while open, so a collapsed row
            // never dangles an aria-controls IDREF (#8166).
            aria-controls={detailsOpen ? detailsId : undefined}
            aria-label={`${detailsOpen ? 'Hide' : 'Show'} details for issue #${issue.issue_number}`}
            className="action-quiet min-h-11 shrink-0 rounded-lg px-3 text-xs font-bold sm:min-h-9"
          >
            {detailsOpen ? 'Hide details' : 'Details'}
          </button>
        )}
      </div>
      {detailsOpen && hasDetails && (
        <div
          id={detailsId}
          data-testid={`drilldown-issue-details-${issue.issue_id}`}
          className="mt-2 min-w-0 space-y-2 border-t border-[var(--theme-border)] pt-2"
        >
          {hasRoles && (
            <p className="min-w-0 break-words text-xs text-[var(--theme-text-muted)]">
              {issue.creator_roles.join(', ')}
            </p>
          )}
          {hasExclusionReason && (
            <p className="min-w-0 break-words text-xs text-[var(--theme-warning)]">
              {issue.exclusion_reason}
            </p>
          )}
          {hasRatingSource && (
            <p className="min-w-0 break-words text-xs text-[var(--theme-text-dim)]">
              Rating source: {issue.effective_rating_source}
              {issue.effective_rating_timestamp && (
                <span className="ml-2">
                  {new Date(issue.effective_rating_timestamp).toLocaleDateString()}
                </span>
              )}
            </p>
          )}
        </div>
      )}
    </div>
  )
}

export function DrilldownIssueList({ issues }: DrilldownIssueListProps) {
  const cards = useIssueCards(issues.map((issue) => issue.issue_id))
  const cardsByIssue = indexIssueCards(cards.data)
  if (issues.length === 0) {
    return (
      <div className="surface-panel rounded-xl p-6 border text-center" style={{ borderColor: 'var(--theme-border)' }}>
        <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          No issues found for this metric.
        </p>
      </div>
    )
  }

  return (
    <div className="space-y-2">
      {issues.map((issue) => (
        <DrilldownIssueRow
          key={issue.issue_id}
          issue={issue}
          card={cardsByIssue.get(issue.issue_id)}
        />
      ))}
    </div>
  )
}
