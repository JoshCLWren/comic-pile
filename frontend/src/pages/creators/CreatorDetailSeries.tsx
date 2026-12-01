import { useState } from 'react'
import { Link } from 'react-router-dom'
import { useCreatorSeriesIssues } from '../../hooks/useCreatorSeriesIssues'
import { indexIssueCards, useIssueCards } from '../../hooks/useIssueCards'
import type { CreatorSeriesGroup } from '../../services/api-creators'
import { IssueRow, RatingValue } from './creatorDetailParts'

/** On-demand, scoped issue evidence behind one series average. */
function SeriesGroupDrilldown({
  creatorKey,
  group,
}: {
  creatorKey: string
  group: CreatorSeriesGroup
}) {
  const { issues, total, isPending, isError, isFetchingMore, hasMore, loadMore } =
    useCreatorSeriesIssues(creatorKey, group.series_key)
  const cards = useIssueCards(issues.map((issue) => issue.issue_id), { enabled: !isPending })
  const cardsByIssue = indexIssueCards(cards.data)

  if (isPending) {
    return (
      <p className="mt-2 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        Loading the issues behind this average…
      </p>
    )
  }

  if (isError && issues.length === 0) {
    return (
      <p className="mt-2 text-xs" role="alert" style={{ color: 'var(--theme-error)' }}>
        Could not load the issues behind this average.
      </p>
    )
  }

  return (
    <>
      <p className="mt-2 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        All verified credits. {total} rated {total === 1 ? 'issue' : 'issues'} back
        this average; each issue counts once even when several roles are credited.
      </p>
      <ul className="mt-2 space-y-2">
        {issues.map((row) => (
          <IssueRow key={row.issue_id} row={row} showRating status="read" card={cardsByIssue.get(row.issue_id)} />
        ))}
      </ul>
      {hasMore && (
        <button
          type="button"
          onClick={loadMore}
          disabled={isFetchingMore}
          className="mt-2 inline-flex items-center rounded-lg border px-3 py-1.5 text-xs font-semibold hover:bg-[var(--theme-bg-page)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-60"
          style={{ borderColor: 'var(--theme-border)', color: 'var(--theme-text-muted)' }}
        >
          {isFetchingMore ? 'Loading…' : `Load more issues (${issues.length} of ${total})`}
        </button>
      )}
      {isError && issues.length > 0 && (
        <p className="mt-2 text-xs" role="alert" style={{ color: 'var(--theme-error)' }}>
          Some additional issues could not be loaded. The issues shown above are complete.
        </p>
      )}
    </>
  )
}

/** One series credit with an expandable, bounded issue drilldown. */
export default function SeriesGroupRow({
  group,
  creatorKey,
}: {
  group: CreatorSeriesGroup
  creatorKey: string
}) {
  const [expanded, setExpanded] = useState(false)
  const panelId = `creator-series-issues-${group.thread_id}`
  return (
    <li className="surface-panel min-w-0 rounded-xl border px-3 py-2" style={{ borderColor: 'var(--theme-border)' }}>
      <Link
        to={`/thread/${group.thread_id}`}
        className="block min-w-0 rounded-lg focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        <span className="block min-w-0 truncate text-sm font-semibold" style={{ color: 'var(--theme-text-primary)' }}>
          {group.thread_title}
        </span>
        <span className="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
          <span>{group.rated_issue_count} {group.rated_issue_count === 1 ? 'issue' : 'issues'}</span>
          {group.average_rating != null && (
            <RatingValue value={group.average_rating} label={`Average ${group.average_rating} out of 5`} />
          )}
          {group.roles.length > 0 && <span className="break-words">{group.roles.join(', ')}</span>}
          <span>
            {group.population_scope === 'all_verified_credits'
              ? 'All verified credits'
              : group.population_scope}
          </span>
        </span>
      </Link>
      <button
        type="button"
        onClick={() => setExpanded((current) => !current)}
        aria-expanded={expanded}
        aria-controls={panelId}
        className="mt-2 inline-flex min-h-8 items-center rounded-lg border px-2 py-1 text-xs font-semibold hover:bg-[var(--theme-bg-page)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        style={{ borderColor: 'var(--theme-border)', color: 'var(--theme-text-muted)' }}
      >
        {expanded
          ? 'Hide issues behind this average'
          : `Show ${group.rated_issue_count} ${group.rated_issue_count === 1 ? 'issue' : 'issues'} behind this average`}
      </button>
      {expanded && (
        <div
          id={panelId}
          className="mt-2 border-t pt-2"
          style={{ borderColor: 'var(--theme-border)' }}
        >
          <SeriesGroupDrilldown creatorKey={creatorKey} group={group} />
        </div>
      )}
    </li>
  )
}
