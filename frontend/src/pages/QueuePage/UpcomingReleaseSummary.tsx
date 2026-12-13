import type { ThreadUpcomingSummary } from '../../types'
import { formatOnSaleDate } from '../../utils/onSaleDate'

interface UpcomingReleaseSummaryProps {
  /** Future unread issues from the Queue projection; absent when none. */
  upcoming?: ThreadUpcomingSummary | null
  className?: string
}

/**
 * Compact upcoming-release disclosure for one Queue series row (#6659).
 *
 * The summary line keeps the next release date and the complete count visible
 * without opening the series; the native `details` element exposes every
 * bounded exact issue to keyboard and screen-reader users. It is a read-only
 * presentation of the server's canonical projection: it never decides
 * eligibility or changes reading state.
 */
export default function UpcomingReleaseSummary({
  upcoming,
  className = '',
}: UpcomingReleaseSummaryProps) {
  if (!upcoming || upcoming.issue_count <= 0) return null
  const countLabel = `${upcoming.issue_count} upcoming issue${
    upcoming.issue_count === 1 ? '' : 's'
  }`
  const next = formatOnSaleDate(upcoming.next_on_sale_date)
  return (
    <details
      className={`mt-1.5 text-xs ${className}`.trim()}
      data-testid="queue-upcoming-summary"
    >
      <summary className="flex min-h-9 cursor-pointer items-center gap-1 font-bold text-[var(--theme-warning)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
        <span>Upcoming</span>
        {next && (
          <>
            <span aria-hidden="true">·</span>
            <span>next {next}</span>
          </>
        )}
        <span aria-hidden="true">·</span>
        <span className="font-semibold text-[var(--theme-text-muted)]">{countLabel}</span>
      </summary>
      <ul
        aria-label={`Upcoming issues in ${countLabel}`}
        className="mt-1 space-y-0.5 pl-4 text-[11px] text-[var(--theme-text-muted)]"
      >
        {upcoming.issues.map((issue) => (
          <li key={issue.issue_id} data-testid={`queue-upcoming-issue-${issue.issue_id}`}>
            #{issue.issue_number}
            <span aria-hidden="true"> · </span>
            <span className="sr-only"> on sale </span>
            {formatOnSaleDate(issue.on_sale_date)}
          </li>
        ))}
      </ul>
      {upcoming.issue_limit_reached && (
        <p className="mt-1 pl-4 text-[11px] text-[var(--theme-text-dim)]">
          More upcoming issues are not shown.
        </p>
      )}
    </details>
  )
}
