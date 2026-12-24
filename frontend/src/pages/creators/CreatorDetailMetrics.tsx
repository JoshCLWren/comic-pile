import { Link } from 'react-router-dom'
import CompactIssueCardTrigger from '../../components/CompactIssueCardTrigger'
import { RatingHistoryChart } from '../../components/RatingHistoryChart'
import type {
  CreatorIssueInsight,
  CreatorIssueRow,
  CreatorInsights,
  CreatorRatingDistribution,
  CreatorRoleStat,
  CreatorSeriesInsight,
} from '../../services/api-creators'
import type { IssueCard } from '../../services/issueCardsApi'
import { threadIssueRoutePath } from '../../utils/threadRoutes'
import { formatBucketRating, RatingValue, SectionHeading } from './creatorDetailParts'

function SeriesInsightCard({ label, insight }: { label: string; insight: CreatorSeriesInsight }) {
  return (
    <li className="surface-panel min-w-0 rounded-xl border px-3 py-2" style={{ borderColor: 'var(--theme-border)' }}>
      <Link
        to={`/thread/${insight.thread_id}`}
        className="block min-w-0 rounded-lg focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        <span className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
          {label}
        </span>
        <span className="mt-0.5 block min-w-0 truncate text-sm font-semibold" style={{ color: 'var(--theme-text-primary)' }}>
          {insight.thread_title}
        </span>
        <span className="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
          <RatingValue value={insight.average_rating} label={`Average ${insight.average_rating} out of 5`} />
          <span>{insight.rated_issue_count} rated {insight.rated_issue_count === 1 ? 'issue' : 'issues'}</span>
          {insight.roles.length > 0 && <span className="break-words">{insight.roles.join(', ')}</span>}
        </span>
      </Link>
    </li>
  )
}

function IssueInsightCard({
  insight,
  card,
}: {
  insight: CreatorIssueInsight
  card?: IssueCard | null
}) {
  return (
    <li className="surface-panel min-w-0 rounded-xl border px-3 py-2" style={{ borderColor: 'var(--theme-border)' }}>
      <CompactIssueCardTrigger
        issueId={insight.issue_id}
        threadTitle={insight.thread_title}
        issueNumber={insight.issue_number}
        status="read"
        rating={insight.effective_rating}
        card={card}
      />
      <div className="mt-1 flex flex-wrap items-center gap-2 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        <RatingValue value={insight.effective_rating} label={`Rated ${insight.effective_rating} out of 5`} />
        {insight.roles.length > 0 && <span className="break-words">{insight.roles.join(', ')}</span>}
        <Link
          to={threadIssueRoutePath(insight.thread_id, insight.issue_id)}
          aria-label={`Open ${insight.thread_title} #${insight.issue_number} in its thread`}
          className="underline"
        >{insight.thread_title} #{insight.issue_number}</Link>
      </div>
    </li>
  )
}

function Highlights({
  insights,
  highestRatedIssues,
  lowestRatedIssues,
  individualIssueCount,
  cardsByIssue,
}: {
  insights: CreatorInsights
  highestRatedIssues: CreatorIssueInsight[]
  lowestRatedIssues: CreatorIssueInsight[]
  individualIssueCount: number
  cardsByIssue: Map<number, IssueCard>
}) {
  return (
    <section aria-labelledby="creator-highlights-heading" className="mt-6">
      <SectionHeading id="creator-highlights-heading">Highlights</SectionHeading>
      <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        What is driving your average. Series comparisons need at least{' '}
        {insights.min_series_sample} rated issues so a single rating cannot outrank a
        longer run.
      </p>

      {insights.series_sample_met ? (
        <ul className="mt-2 grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
          {insights.strongest_series && (
            <SeriesInsightCard label="Strongest series" insight={insights.strongest_series} />
          )}
          {insights.weakest_series && (
            <SeriesInsightCard label="Weakest series" insight={insights.weakest_series} />
          )}
          {insights.most_rated_series && (
            <SeriesInsightCard label="Most rated series" insight={insights.most_rated_series} />
          )}
        </ul>
      ) : (
        <p className="mt-2 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          {insights.series_message === 'Series with enough rated issues are not compared yet because creator metadata is still incomplete.'
            ? 'Some series have enough rated issues, but we cannot compare them yet because creator info is incomplete.'
            : insights.series_message ?? 'Series comparisons are not available yet.'}
        </p>
      )}

      {insights.excluded_incomplete_series_count > 0 && (
        <p className="mt-2 text-xs" role="note" style={{ color: 'var(--theme-text-muted)' }}>
          {insights.excluded_incomplete_series_count} series with rated work{' '}
          {insights.excluded_incomplete_series_count === 1 ? 'is' : 'are'} not compared
          because creator info is incomplete. The real counts may be higher.
        </p>
      )}

      {(highestRatedIssues.length > 0 || lowestRatedIssues.length > 0) && (
        <>
          <h3 className="mt-4 text-sm font-bold" style={{ color: 'var(--theme-text-primary)' }}>
            Individual issues
          </h3>
          <p className="mt-0.5 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            {insights.individual_issues_combined && (
              <>
                Only {individualIssueCount} rated{' '}
                {individualIssueCount === 1 ? 'issue' : 'issues'}, so there is no separate
                highest and lowest.{' '}
              </>
            )}
            Single ratings only, not an overall best or worst verdict on the creator.
          </p>
          {insights.individual_issues_combined ? (
            <div className="mt-2 min-w-0">
              <h4 className="text-sm font-bold" style={{ color: 'var(--theme-text-primary)' }}>
                Rated issues
              </h4>
              <ul className="mt-1 space-y-2">
                {[...highestRatedIssues, ...lowestRatedIssues].map((insight) => (
                  <IssueInsightCard key={insight.issue_id} insight={insight} card={cardsByIssue.get(insight.issue_id)} />
                ))}
              </ul>
            </div>
          ) : (
            <div className="mt-2 grid grid-cols-1 gap-4 sm:grid-cols-2">
              {highestRatedIssues.length > 0 && (
                <div className="min-w-0">
                  <h4 className="text-sm font-bold" style={{ color: 'var(--theme-text-primary)' }}>
                    Highest-rated issues
                  </h4>
                  <ul className="mt-1 space-y-2">
                    {highestRatedIssues.map((insight) => (
                      <IssueInsightCard key={insight.issue_id} insight={insight} card={cardsByIssue.get(insight.issue_id)} />
                    ))}
                  </ul>
                </div>
              )}
              {lowestRatedIssues.length > 0 && (
                <div className="min-w-0">
                  <h4 className="text-sm font-bold" style={{ color: 'var(--theme-text-primary)' }}>
                    Lowest-rated issues
                  </h4>
                  <ul className="mt-1 space-y-2">
                    {lowestRatedIssues.map((insight) => (
                      <IssueInsightCard key={insight.issue_id} insight={insight} card={cardsByIssue.get(insight.issue_id)} />
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )}
        </>
      )}
    </section>
  )
}

function Distribution({
  distribution,
  ratingsPartial,
}: {
  distribution: CreatorRatingDistribution
  ratingsPartial: boolean
}) {
  const maxCount = Math.max(...distribution.buckets.map((bucket) => bucket.count), 1)
  return (
    <section aria-labelledby="creator-distribution-heading" className="mt-6">
      <SectionHeading id="creator-distribution-heading">Rating distribution</SectionHeading>
      <div className="surface-panel mt-2 rounded-xl border p-4 md:p-6" style={{ borderColor: 'var(--theme-border)' }}>
        <dl className="flex flex-wrap gap-x-6 gap-y-2 text-sm">
          <div>
            <dt className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>Median</dt>
            <dd className="font-bold" style={{ color: 'var(--theme-text-primary)' }}>{formatBucketRating(distribution.median_rating)}★</dd>
          </div>
          <div>
            <dt className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>Range</dt>
            <dd className="font-bold" style={{ color: 'var(--theme-text-primary)' }}>
              {formatBucketRating(distribution.min_rating)}★–{formatBucketRating(distribution.max_rating)}★
            </dd>
          </div>
          <div>
            <dt className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>Average</dt>
            <dd className="font-bold" style={{ color: 'var(--theme-text-primary)' }}>{distribution.mean_rating.toFixed(2)}★</dd>
          </div>
          <div>
            <dt className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>Sample</dt>
            <dd className="font-bold" style={{ color: 'var(--theme-text-primary)' }}>{distribution.sample_count} issue{distribution.sample_count === 1 ? '' : 's'}</dd>
          </div>
        </dl>
        <ul className="mt-3 space-y-1" aria-label="Ratings per half-star bucket">
          {distribution.buckets.map((bucket) => (
            <li key={bucket.rating} className="flex items-center gap-2 text-xs" aria-label={`${bucket.count} rating${bucket.count === 1 ? '' : 's'} at ${formatBucketRating(bucket.rating)} stars`}>
              <span className="w-10 shrink-0 text-right font-semibold" style={{ color: 'var(--theme-text-muted)' }}>
                {formatBucketRating(bucket.rating)}★
              </span>
              <span className="block h-3 rounded" style={{ width: `${Math.max((bucket.count / maxCount) * 60, bucket.count > 0 ? 4 : 0)}%`, backgroundColor: 'var(--theme-personal-accent)' }} aria-hidden="true" />
              <span style={{ color: 'var(--theme-text-muted)' }}>{bucket.count}</span>
            </li>
          ))}
        </ul>
        {ratingsPartial && (
          <p className="mt-3 text-xs" style={{ color: 'var(--theme-text-muted)' }} role="note">
            This chart shows only rated issues with confirmed creator info. The real counts may be higher.
          </p>
        )}
      </div>
    </section>
  )
}

export default function CreatorDetailMetrics({
  insights,
  highestRatedIssues,
  lowestRatedIssues,
  individualIssueCount,
  cardsByIssue,
  ratedIssues,
  summaryRatingsCount,
  ratingsPartial,
  ratingDistribution,
  roleStats,
}: {
  insights: CreatorInsights | null
  highestRatedIssues: CreatorIssueInsight[]
  lowestRatedIssues: CreatorIssueInsight[]
  individualIssueCount: number
  cardsByIssue: Map<number, IssueCard>
  ratedIssues: CreatorIssueRow[]
  summaryRatingsCount: number
  ratingsPartial: boolean
  ratingDistribution: CreatorRatingDistribution | null
  roleStats: CreatorRoleStat[]
}) {
  return (
    <>
      {insights && (
        <Highlights
          insights={insights}
          highestRatedIssues={highestRatedIssues}
          lowestRatedIssues={lowestRatedIssues}
          individualIssueCount={individualIssueCount}
          cardsByIssue={cardsByIssue}
        />
      )}

      {summaryRatingsCount > 0 && (
        <section aria-labelledby="creator-rating-history-heading" className="mt-6">
          <SectionHeading id="creator-rating-history-heading">Rating history</SectionHeading>
          <div className="mt-2">
            <RatingHistoryChart ratedIssues={ratedIssues} totalRatings={summaryRatingsCount} />
          </div>
          {ratingsPartial && (
            <p className="mt-2 text-xs" style={{ color: 'var(--theme-text-muted)' }} role="note">
              This history shows only rated issues with confirmed creator info. The real number of ratings may be higher.
            </p>
          )}
        </section>
      )}

      {ratingDistribution != null && <Distribution distribution={ratingDistribution} ratingsPartial={ratingsPartial} />}

      {roleStats.length > 0 && (
        <section aria-labelledby="creator-roles-heading" className="mt-6">
          <SectionHeading id="creator-roles-heading">Roles</SectionHeading>
          <p className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            Issues may appear under multiple roles. The average rating uses only the rated subset.
          </p>
          <ul className="mt-2 grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
            {roleStats.map((stat) => (
              <li key={stat.role} className="surface-panel min-w-0 rounded-xl border px-3 py-2" style={{ borderColor: 'var(--theme-border)' }}>
                <p className="break-words text-sm font-bold" style={{ color: 'var(--theme-text-primary)' }}>{stat.role}</p>
                <p className="mt-0.5 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
                  {stat.issue_count} credited {stat.issue_count === 1 ? 'issue' : 'issues'}
                  {stat.average_rating != null && stat.rated_issue_count > 0 ? (
                    <> · {stat.average_rating.toFixed(1)}★ across {stat.rated_issue_count} rating{stat.rated_issue_count === 1 ? '' : 's'}</>
                  ) : (
                    ' · unrated'
                  )}
                </p>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  )
}
