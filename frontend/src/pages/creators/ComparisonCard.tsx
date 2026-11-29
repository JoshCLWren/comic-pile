import { Link } from 'react-router-dom'
import type { CreatorComparisonItem } from '../../types'
import { creatorRoutePath, parseCreatorKey } from '../../utils/creatorKey'
import {
  IssueDrilldown,
  MetricValueButton,
  RatingDistributionBar,
  RatingValue,
  RoleStatRow,
  SeriesLink,
  SmallSampleBadge,
} from './ComparisonMetrics'

/** One creator's real personal metrics, comparable card by card. */
export default function ComparisonCard({ item }: { item: CreatorComparisonItem }) {
  const totalRatings = item.ratings_count
  const hasRatings = totalRatings > 0
  const isValidKey = parseCreatorKey(item.canonical_creator_key) != null
  const detailPath = isValidKey ? creatorRoutePath(item.canonical_creator_key) : null

  return (
    <section
      data-testid="creator-comparison-card"
      className="surface-panel min-w-0 rounded-xl border p-4 md:p-6"
      style={{ borderColor: 'var(--theme-border)' }}
    >
      <header className="mb-4">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div className="min-w-0">
            {detailPath ? (
              <Link
                to={detailPath}
                className="break-words text-xl font-bold leading-tight hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] rounded"
                style={{ color: 'var(--theme-text-primary)' }}
              >
                {item.display_name}
              </Link>
            ) : (
              <h2 className="break-words text-xl font-bold leading-tight" style={{ color: 'var(--theme-text-primary)' }}>
                {item.display_name}
              </h2>
            )}
            {item.normalized_roles.length > 0 && (
              <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
                {item.normalized_roles.join(', ')}
              </p>
            )}
          </div>
          {item.insufficient_data && <SmallSampleBadge />}
        </div>
      </header>

      <div className="grid grid-cols-2 gap-4">
        <div className="min-w-0">
          <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
            Average rating
          </p>
          {hasRatings ? (
            <p className="text-2xl font-black leading-tight md:text-3xl" style={{ color: 'var(--theme-personal-accent)' }} aria-label={`Average rating ${item.average_rating} out of 5 from ${item.ratings_count} ${item.ratings_count === 1 ? 'rating' : 'ratings'}`}>
              <RatingValue value={item.average_rating!} label={`Average ${item.average_rating} out of 5 from ${item.ratings_count} ${item.ratings_count === 1 ? 'rating' : 'ratings'}`} metricType="average-rating" metricLabel={`Average rating for ${item.display_name}`} />
            </p>
          ) : (
            <p className="text-lg font-bold" style={{ color: 'var(--theme-text-muted)' }}>No ratings yet</p>
          )}
        </div>

        <div className="min-w-0">
          <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
            Median rating
          </p>
          {item.median_rating != null ? (
            <RatingValue
              value={item.median_rating}
              label={`Median ${item.median_rating} out of 5`}
              className="text-2xl font-black leading-tight md:text-3xl"
              metricType="median-rating"
              metricLabel={`Median rating for ${item.display_name}`}
            />
          ) : (
            <p className="text-lg font-bold" style={{ color: 'var(--theme-text-muted)' }}>{hasRatings ? 'N/A' : 'No ratings yet'}</p>
          )}
        </div>

        <div className="min-w-0">
          <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
            Rated issues
          </p>
          <MetricValueButton
            metricType="rated-issue-count"
            metricLabel={`Rated issues for ${item.display_name}`}
            className="text-lg font-bold"
            style={{ color: 'var(--theme-text-primary)' }}
            ariaLabel={`View details for ${item.ratings_count} rated issues`}
            title={`View details for ${item.ratings_count} rated issues`}
          >
            {item.ratings_count}
          </MetricValueButton>
        </div>

        <div className="min-w-0">
          <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
            5★ rate
          </p>
          {item.top_rating_rate != null ? (
            <MetricValueButton
              metricType="five-star-rate"
              metricLabel={`5★ rating rate for ${item.display_name}`}
              className="text-lg font-bold"
              style={{ color: 'var(--theme-personal-accent)' }}
              ariaLabel={`View details for ${(item.top_rating_rate * 100).toFixed(1)}% 5-star rate`}
              title={`View details for ${(item.top_rating_rate * 100).toFixed(1)}% 5-star rate`}
            >
              {(item.top_rating_rate * 100).toFixed(1)}%
            </MetricValueButton>
          ) : (
            <p className="text-lg font-bold" style={{ color: 'var(--theme-text-muted)' }}>{hasRatings ? '0%' : 'N/A'}</p>
          )}
        </div>

        <div className="col-span-full min-w-0">
          <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
            Rating distribution
          </p>
          <RatingDistributionBar distribution={item.rating_distribution} totalCount={totalRatings} />
        </div>

        <div className="col-span-full min-w-0">
          <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
            Unread in your library
          </p>
          <MetricValueButton
            metricType="unread-count"
            metricLabel={`Unread issues for ${item.display_name}`}
            className="text-lg font-bold"
            style={{ color: 'var(--theme-text-primary)' }}
            ariaLabel={`View details for ${item.unread_upcoming_count} unread issues`}
            title={`View details for ${item.unread_upcoming_count} unread issues`}
          >
            {item.unread_upcoming_count}
          </MetricValueButton>
          <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            Unread issues by this creator already in your library — not queue order or roll eligibility.
          </p>
          <IssueDrilldown
            refs={item.unread_issue_refs}
            totalCount={item.unread_upcoming_count}
            maxRefs={item.max_issue_refs_per_group}
            detailPath={detailPath}
            groupLabel={`Unread issues by ${item.display_name}`}
          />
        </div>

        {item.read_unrated_count > 0 && (
          <div className="col-span-full min-w-0">
            <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
              Read with no stored rating
            </p>
            <MetricValueButton
              metricType="read-unrated-count"
              metricLabel={`Read unrated issues for ${item.display_name}`}
              className="text-lg font-bold"
              style={{ color: 'var(--theme-text-primary)' }}
              ariaLabel={`View details for ${item.read_unrated_count} read issues with no stored rating`}
              title={`View details for ${item.read_unrated_count} read issues with no stored rating`}
            >
              {item.read_unrated_count}
            </MetricValueButton>
            <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
              Read issues by this creator with no stored rating.
            </p>
            <IssueDrilldown
              refs={item.read_unrated_issue_refs}
              totalCount={item.read_unrated_count}
              maxRefs={item.max_issue_refs_per_group}
              detailPath={detailPath}
              groupLabel={`Read issues by ${item.display_name} with no stored rating`}
            />
          </div>
        )}
      </div>

      {item.role_stats.length > 0 && (
        <div className="mt-6">
          <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
            Role breakdown
          </p>
          <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            Issues may appear under multiple roles. The average rating uses only the rated subset.
          </p>
          <ul className="mt-2 grid grid-cols-1 gap-2 sm:grid-cols-2">
            {item.role_stats.map((stat) => (
              <RoleStatRow key={stat.role} stat={stat} />
            ))}
          </ul>
        </div>
      )}

      <div className="mt-6">
        <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
          Strongest series
        </p>
        {item.strongest_series.length > 0 ? (
          <ul className="mt-2 space-y-2">
            {item.strongest_series.map((aggregate) => (
              <li key={aggregate.thread_id}>
                <SeriesLink aggregate={aggregate} />
              </li>
            ))}
          </ul>
        ) : (
          <p className="mt-2 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            No series has {item.min_rated_issues_per_series} rated issues yet, so there is no
            strongest series to rank.
          </p>
        )}
      </div>
    </section>
  )
}
