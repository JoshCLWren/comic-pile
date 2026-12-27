import { useMemo, useState } from 'react'
import { useParams, useSearchParams } from 'react-router-dom'
import { useCreatorDetail } from '../hooks/useCreatorDetail'
import { useCreatorTeamChemistry } from '../hooks/useCreatorTeamChemistry'
import { parseCreatorKey } from '../utils/creatorKey'
import Breadcrumbs from '../components/Breadcrumbs'
import { ComicIssueCover } from '../components/ComicIssueCard'
import { indexIssueCards, useIssueCards } from '../hooks/useIssueCards'
import DataSourceCredit, { comicVineSource } from '../components/DataSourceCredit'
import type { IssueCard } from '../services/issueCardsApi'
import CreatorDetailMetrics from './creators/CreatorDetailMetrics'
import CreatorDetailCollections from './creators/CreatorDetailCollections'
import { parseSelectionKeys } from './creators/CreatorSelection'
import { CreatorDetailStates } from './creators/creatorDetailParts'

/**
 * Real cover art for this creator's issues, supplied by the one owner-scoped
 * issue-card batch the page already owns. The directory projection carries no
 * issue ids, so no per-creator or per-cover request fan-out is introduced here.
 */
function creatorCoverIssues(
  ids: number[],
  cardsByIssue: Map<number, IssueCard>,
) {
  const seen = new Set<number>()
  const covers: Array<{ issueId: number; title: string; number: string; url: string }> = []
  for (const issueId of ids) {
    if (seen.has(issueId)) continue
    seen.add(issueId)
    const card = cardsByIssue.get(issueId)
    if (card?.cover_image_url) {
      covers.push({
        issueId,
        title: card.thread_title,
        number: card.issue_number,
        url: card.cover_image_url,
      })
    }
    if (covers.length === 3) break
  }
  return covers
}

export default function CreatorDetailPage() {
  const { creatorKey } = useParams<{ creatorKey: string }>()
  const [searchParams] = useSearchParams()
  const isValidKey = parseCreatorKey(creatorKey) != null
  // The directory passes its validated comparison keys through the detail URL,
  // so the breadcrumb returns to the same URL-backed selection instead of
  // silently dropping it. Malformed or duplicate keys are dropped.
  const creatorsReturnUrl = useMemo(() => {
    const keys = Array.from(parseSelectionKeys(searchParams.get('keys')))
    return keys.length > 0
      ? `/creators?keys=${encodeURIComponent(keys.join(','))}`
      : '/creators'
  }, [searchParams])
  // Team chemistry is a library-wide aggregation, so it stays inert until the
  // reader explicitly asks for this optional panel.
  const [showTeamChemistry, setShowTeamChemistry] = useState(false)

  const {
    summary,
    coverage,
    roleStats,
    ratingDistribution,
    insights,
    seriesGroups,
    seriesGroupsTotal,
    seriesGroupsComplete,
    ratedIssues,
    headlineRoles,
    readUnratedIssues,
    upcomingIssues,
    isPending,
    isFetchingMore,
    isError,
    error,
    hasMore,
    loadMore,
    refetch,
  } = useCreatorDetail(isValidKey ? creatorKey : null)
  const {
    data: teamChemistry,
    isError: teamChemistryError,
    refetch: refetchTeamChemistry,
  } = useCreatorTeamChemistry(isValidKey && showTeamChemistry)
  // Hook stays above every loading/error return. Only rendered owner issue
  // identities enter the bounded projection, never whole-series summaries.
  const creatorCards = useIssueCards([
    ...ratedIssues.map((issue) => issue.issue_id),
    ...upcomingIssues.map((issue) => issue.issue_id),
    ...readUnratedIssues.map((issue) => issue.issue_id),
    ...(insights?.highest_rated_issues ?? []).map((issue) => issue.issue_id),
    ...(insights?.lowest_rated_issues ?? []).map((issue) => issue.issue_id),
  ], { enabled: isValidKey && !isPending })
  const cardsByIssue = indexIssueCards(creatorCards.data)

  if (!isValidKey || isPending || !summary || !coverage) {
    return (
      <CreatorDetailStates
        isValidKey={isValidKey}
        isPending={isPending}
        hasSummary={summary != null && coverage != null}
        error={error}
        refetch={() => void refetch()}
      />
    )
  }

  const ratingsPartial = !coverage.ratings_complete
  const upcomingPartial = !coverage.upcoming_complete
  const readUnratedPartial = !coverage.read_unrated_complete
  // An issue is never shown as both the highest and the lowest one (#3946).
  const highestRatedIssues = insights?.highest_rated_issues ?? []
  const highestRatedIssueIds = new Set(highestRatedIssues.map((insight) => insight.issue_id))
  const lowestRatedIssues = (insights?.lowest_rated_issues ?? []).filter(
    (insight) => !highestRatedIssueIds.has(insight.issue_id),
  )
  const individualIssueCount = highestRatedIssues.length + lowestRatedIssues.length
  const covers = creatorCoverIssues(
    [
      ...ratedIssues.map((issue) => issue.issue_id),
      ...upcomingIssues.map((issue) => issue.issue_id),
      ...readUnratedIssues.map((issue) => issue.issue_id),
      ...(insights?.highest_rated_issues ?? []).map((issue) => issue.issue_id),
    ],
    cardsByIssue,
  )

  return (
    <div className="cover-wall-backing mx-auto w-full max-w-5xl px-4 py-4 md:px-6">
      <Breadcrumbs
        items={[{ label: 'Creators', to: creatorsReturnUrl }, { label: 'Creator' }]}
      />
      <h1 className="mt-1 break-words text-xl font-bold leading-tight md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
        {summary.display_name}
      </h1>

      <section
        aria-labelledby="creator-summary-heading"
        className="surface-panel mt-4 grid grid-cols-1 gap-4 rounded-2xl border p-4 md:p-6 sm:grid-cols-[auto_minmax(0,1fr)]"
        style={{ borderColor: 'var(--theme-border)' }}
      >
        <h2 id="creator-summary-heading" className="sr-only">Summary</h2>
        {covers.length > 0 && (
          /* The strip hugs its own content on the cross axis: the summary grid
             row is sized by the text column, and a stretched flex row would
             override the frames' 2:3 aspect ratio and squeeze the artwork
             (#6329). */
          <div className="flex items-start gap-2 self-start" data-testid="creator-cover-strip" aria-label="Comics by this creator">
            {covers.map((cover) => (
              <ComicIssueCover
                key={cover.issueId}
                issueId={cover.issueId}
                coverImageUrl={cover.url}
                threadTitle={cover.title}
                issueNumber={cover.number}
                variant="compact"
                testId="creator-cover-strip-cover"
                placeholderTestId="creator-cover-strip-placeholder"
              />
            ))}
          </div>
        )}
        <div className="min-w-0">
          <div className="flex flex-wrap items-end gap-x-6 gap-y-3">
            <div className="min-w-0">
              <p className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>
                Your average
              </p>
              {summary.average_rating != null ? (
                <p className="text-3xl font-black leading-tight" style={{ color: 'var(--theme-personal-accent)' }} aria-label={`Average rating ${summary.average_rating} out of 5 from ${summary.ratings_count} ${summary.ratings_count === 1 ? 'rating' : 'ratings'}`}>
                  {summary.average_rating.toFixed(1)}★
                </p>
              ) : (
                <p className="text-lg font-bold" style={{ color: 'var(--theme-text-muted)' }}>
                  No ratings yet
                </p>
              )}
            </div>
            <dl className="flex flex-wrap gap-x-6 gap-y-2 text-sm">
              <div>
                <dt className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>Rated (headline roles)</dt>
                <dd className="font-bold" style={{ color: 'var(--theme-text-primary)' }}>{summary.ratings_count}</dd>
              </div>
              <div>
                <dt className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>Upcoming</dt>
                <dd className="font-bold" style={{ color: 'var(--theme-text-primary)' }}>{summary.upcoming_count}</dd>
              </div>
              {summary.read_unrated_count > 0 && (
                <div>
                  <dt className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>Read, not rated</dt>
                  <dd className="font-bold" style={{ color: 'var(--theme-text-primary)' }}>{summary.read_unrated_count}</dd>
                </div>
              )}
            </dl>
          </div>
          {(ratingsPartial || upcomingPartial || readUnratedPartial) && (
            <p className="mt-3 text-xs" style={{ color: 'var(--theme-text-muted)' }} role="note">
              {[
                ratingsPartial ? 'Some rated issues are still missing creator info, so rated results are incomplete.' : null,
                upcomingPartial ? 'Some unread issues are still missing creator info, so upcoming results are incomplete.' : null,
                readUnratedPartial ? 'Some read issues are still missing creator info, so results for comics read but not rated are incomplete.' : null,
              ].filter(Boolean).join(' ')}
              {' '}The real counts may be higher.
            </p>
          )}
          <p className="mt-3 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            These are personal ratings from your own reading history, not public reputation.
          </p>
        </div>
      </section>

      <CreatorDetailMetrics
        insights={insights}
        highestRatedIssues={highestRatedIssues}
        lowestRatedIssues={lowestRatedIssues}
        individualIssueCount={individualIssueCount}
        cardsByIssue={cardsByIssue}
        ratedIssues={ratedIssues}
        summaryRatingsCount={summary.ratings_count}
        ratingsPartial={ratingsPartial}
        ratingDistribution={ratingDistribution}
        roleStats={roleStats}
      />

      <CreatorDetailCollections
        seriesGroups={seriesGroups}
        seriesGroupsTotal={seriesGroupsTotal}
        seriesGroupsComplete={seriesGroupsComplete}
        creatorKey={summary.canonical_creator_key}
        ratedIssues={ratedIssues}
        summaryRatingsCount={summary.ratings_count}
        headlineRoles={headlineRoles}
        ratingsPartial={ratingsPartial}
        upcomingIssues={upcomingIssues}
        summaryUpcomingCount={summary.upcoming_count}
        upcomingPartial={upcomingPartial}
        readUnratedIssues={readUnratedIssues}
        readUnratedPartial={readUnratedPartial}
        cardsByIssue={cardsByIssue}
        showTeamChemistry={showTeamChemistry}
        onToggleTeamChemistry={() => setShowTeamChemistry((visible) => !visible)}
        teamChemistry={teamChemistry}
        teamChemistryError={teamChemistryError}
        refetchTeamChemistry={() => void refetchTeamChemistry()}
        isError={isError}
        isFetchingMore={isFetchingMore}
        hasMore={hasMore}
        loadMore={() => void loadMore()}
      />
      <DataSourceCredit className="mt-6 pb-2" sources={[comicVineSource()]} />
    </div>
  )
}
