import { createContext, useContext, type CSSProperties, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import CompactIssueCardTrigger from '../../components/CompactIssueCardTrigger'
import { indexIssueCards, useIssueCards } from '../../hooks/useIssueCards'
import type {
  CreatorComparisonIssueRef,
  CreatorComparisonRoleStat,
  CreatorComparisonSeriesAggregate,
} from '../../types'
import { SMALL_SAMPLE_THRESHOLD } from '../../utils/creatorUtils'
import { threadIssueRoutePath } from '../../utils/threadRoutes'

export interface MetricClickParams {
  role?: string
  ratingValue?: string
  seriesKey?: string
}

type MetricClickHandler = (metricType: string, metricLabel: string, params?: MetricClickParams) => void

// Evidence-view wiring (#3460). Every headline metric, distribution bucket,
// role and series rating opens the metric drilldown. A per-card provider scopes
// the handler to the creator whose card rendered the control.
export const MetricClickContext = createContext<MetricClickHandler | null>(null)

export function useMetricClick(): MetricClickHandler {
  return useContext(MetricClickContext) ?? (() => {})
}

export function RatingValue({
  value,
  label,
  metricType,
  metricLabel,
  params,
  className = 'font-bold',
}: {
  value: number
  label: string
  metricType: string
  metricLabel: string
  params?: MetricClickParams
  className?: string
}) {
  const onMetricClick = useMetricClick()
  return (
    <button
      type="button"
      onClick={() => onMetricClick(metricType, metricLabel, params)}
      className={`${className} rounded hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]`}
      style={{ color: 'var(--theme-personal-accent)' }}
      aria-label={label}
      title={`View details for ${label}`}
    >
      {value.toFixed(1)}★
    </button>
  )
}

export function MetricValueButton({
  metricType,
  metricLabel,
  params,
  className,
  style,
  ariaLabel,
  title,
  children,
}: {
  metricType: string
  metricLabel: string
  params?: MetricClickParams
  className: string
  style: CSSProperties
  ariaLabel: string
  title: string
  children: ReactNode
}) {
  const onMetricClick = useMetricClick()
  return (
    <button
      type="button"
      onClick={() => onMetricClick(metricType, metricLabel, params)}
      className={`${className} rounded hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]`}
      style={style}
      aria-label={ariaLabel}
      title={title}
    >
      {children}
    </button>
  )
}

export function SmallSampleBadge() {
  return (
    <span
      className="inline-flex items-center rounded-full border border-[var(--theme-warning)] px-2 py-0.5 text-xs font-semibold"
      style={{ color: 'var(--theme-warning)' }}
      title={`Small sample: fewer than ${SMALL_SAMPLE_THRESHOLD} rated comics`}
    >
      Small sample
    </span>
  )
}

export function SeriesLink({ aggregate }: { aggregate: CreatorComparisonSeriesAggregate }) {
  return (
    <div className="min-w-0">
      <Link
        to={`/thread/${aggregate.thread_id}`}
        className="block min-w-0 truncate rounded-lg text-sm font-semibold hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        style={{ color: 'var(--theme-text-primary)' }}
      >
        {aggregate.thread_title}
      </Link>
      <span className="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        <span>{aggregate.issue_count} {aggregate.issue_count === 1 ? 'issue' : 'issues'}</span>
        <span>{aggregate.rated_issue_count} rated</span>
        <RatingValue
          value={aggregate.average_rating}
          label={`Average ${aggregate.average_rating} out of 5`}
          metricType="series-stats"
          metricLabel={`Series: ${aggregate.thread_title}`}
          params={{ seriesKey: `thread:${aggregate.thread_id}` }}
        />
      </span>
    </div>
  )
}

export function RoleStatRow({ stat }: { stat: CreatorComparisonRoleStat }) {
  const onMetricClick = useMetricClick()
  const openRoleDrilldown = () => onMetricClick('role-stats', `Role: ${stat.role}`, { role: stat.role })
  return (
    <li className="surface-panel min-w-0 rounded-xl border px-3 py-2" style={{ borderColor: 'var(--theme-border)' }}>
      <button
        type="button"
        onClick={openRoleDrilldown}
        className="block w-full truncate rounded text-left text-sm font-bold hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        style={{ color: 'var(--theme-text-primary)' }}
        title={stat.role}
      >
        {stat.role}
      </button>
      <p className="mt-0.5 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        {stat.issue_count} {stat.issue_count === 1 ? 'issue' : 'issues'}
        <> · {stat.rated_issue_count} rated</>
        {stat.average_rating != null ? (
          <> · <RatingValue value={stat.average_rating} label={`Average ${stat.average_rating} out of 5 as ${stat.role}`} metricType="role-stats" metricLabel={`Role: ${stat.role}`} params={{ role: stat.role }} /></>
        ) : (
          ' · unrated'
        )}
      </p>
    </li>
  )
}

export function RatingDistributionBar({
  distribution,
  totalCount,
}: {
  distribution: Record<string, number>
  totalCount: number
}) {
  // ComicPile rates on a 1-5 scale with 0.5 increments. Only buckets with at
  // least one rating render (#3329); bars use a shared 0-100% scale so creators
  // with very different sample sizes stay directly comparable.
  const onMetricClick = useMetricClick()
  const total = totalCount > 0 ? totalCount : 0
  const buckets = Object.entries(distribution)
    .map(([rating, count]) => ({ rating, count }))
    .filter(({ rating, count }) => count > 0 && Number.isFinite(Number(rating)))
    .sort((a, b) => Number(b.rating) - Number(a.rating))

  if (total === 0 || buckets.length === 0) {
    return (
      <p
        data-testid="rating-distribution"
        aria-label={`Rating distribution across ${total} rated issue${total === 1 ? '' : 's'}`}
        className="text-xs"
        style={{ color: 'var(--theme-text-muted)' }}
      >
        No ratings yet
      </p>
    )
  }

  return (
    <div
      role="list"
      aria-label={`Rating distribution across ${total} rated issue${total === 1 ? '' : 's'}`}
      data-testid="rating-distribution"
      className="space-y-1"
    >
      {buckets.map(({ rating, count }) => {
        const percentage = total > 0 ? (count / total) * 100 : 0
        return (
          <div
            key={rating}
            role="listitem"
            className="flex items-center gap-2 text-xs"
            style={{ color: 'var(--theme-text-muted)' }}
            aria-label={`${rating}★: ${count} rating${count === 1 ? '' : 's'}, ${percentage.toFixed(1)}%`}
          >
            <button
              type="button"
              onClick={() => onMetricClick('rating-distribution', `Rating distribution for ${rating}★`, { ratingValue: rating })}
              className="w-6 rounded text-right font-medium hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              aria-label={`View the ${count} issue${count === 1 ? '' : 's'} rated ${rating}★`}
              title={`View the ${count} issue${count === 1 ? '' : 's'} rated ${rating}★ (${percentage.toFixed(1)}%)`}
            >
              {rating}★
            </button>
            <div className="flex-1 h-2 rounded bg-[var(--theme-border)] overflow-hidden">
              <div
                className="h-full rounded"
                style={{
                  width: `${percentage}%`,
                  backgroundColor: 'var(--theme-personal-accent)',
                  transition: 'width 0.3s ease',
                }}
              />
            </div>
            <span className="w-20 text-right" aria-hidden="true">
              {`${count} · ${percentage.toFixed(1)}%`}
            </span>
          </div>
        )
      })}
    </div>
  )
}

export function IssueDrilldown({
  refs,
  totalCount,
  maxRefs,
  detailPath,
  groupLabel,
}: {
  refs: CreatorComparisonIssueRef[]
  totalCount: number
  maxRefs: number
  detailPath: string | null
  groupLabel: string
}) {
  // One bounded batch provides identity/cover for every exact issue here.
  const cards = useIssueCards(refs.map((ref) => ref.issue_id))
  const cardsByIssue = indexIssueCards(cards.data)
  if (refs.length === 0) return null
  return (
    <div className="mt-2">
      <ul className="space-y-1" aria-label={groupLabel}>
        {refs.map((ref) => (
          <li key={ref.issue_id} className="min-w-0">
            <CompactIssueCardTrigger
              issueId={ref.issue_id}
              card={cardsByIssue.get(ref.issue_id)}
              threadTitle={ref.thread_title}
              issueNumber={ref.issue_number}
            />
            <Link
              to={threadIssueRoutePath(ref.thread_id, ref.issue_id)}
              className="block text-xs font-semibold underline text-[var(--theme-text-muted)]"
            >{ref.thread_title} #{ref.issue_number}</Link>
          </li>
        ))}
      </ul>
      {totalCount > refs.length && (
        <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
          Showing {refs.length} of {totalCount} (first {maxRefs}).
          {detailPath ? (
            <>
              {' '}
              <Link
                to={detailPath}
                className="font-bold underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              >
                See the full list on creator detail.
              </Link>
            </>
          ) : null}
        </p>
      )}
    </div>
  )
}

/**
 * Column packing for the comparison-card grid. Four creators use two columns
 * so no orphan card forces an overflow column (#3459); three keep desktop
 * packing that fills the row.
 */
export function comparisonGridClasses(count: number): string {
  if (count <= 1) return 'grid-cols-1'
  if (count === 3) return 'grid-cols-1 md:grid-cols-2 lg:grid-cols-3'
  return 'grid-cols-1 md:grid-cols-2'
}
