import CreatorTeamChemistrySection from '../../components/CreatorTeamChemistrySection'
import type {
  CreatorIssueRow,
  CreatorSeriesGroup,
} from '../../services/api-creators'
import type { IssueCard } from '../../services/issueCardsApi'
import type { CreatorTeamChemistryResponse } from '../../types/index'
import { IssueRow, SectionHeading } from './creatorDetailParts'
import SeriesGroupRow from './CreatorDetailSeries'

function IssueList({
  rows,
  cardsByIssue,
  status,
  showRating,
}: {
  rows: CreatorIssueRow[]
  cardsByIssue: Map<number, IssueCard>
  status?: 'read' | 'unread'
  showRating: boolean
}) {
  return (
    <ul className="mt-2 grid grid-cols-1 gap-2 sm:grid-cols-2">
      {rows.map((row) => (
        <IssueRow
          key={row.issue_id}
          row={row}
          showRating={showRating}
          status={status}
          card={cardsByIssue.get(row.issue_id)}
        />
      ))}
    </ul>
  )
}

/** Series, rated, upcoming and read-but-unrated exploration over real credits. */
export default function CreatorDetailCollections({
  seriesGroups,
  seriesGroupsTotal,
  seriesGroupsComplete,
  creatorKey,
  ratedIssues,
  summaryRatingsCount,
  headlineRoles,
  ratingsPartial,
  upcomingIssues,
  summaryUpcomingCount,
  upcomingPartial,
  readUnratedIssues,
  readUnratedPartial,
  cardsByIssue,
  showTeamChemistry,
  onToggleTeamChemistry,
  teamChemistry,
  teamChemistryError,
  refetchTeamChemistry,
  isError,
  isFetchingMore,
  hasMore,
  loadMore,
}: {
  seriesGroups: CreatorSeriesGroup[]
  seriesGroupsTotal: number
  seriesGroupsComplete: boolean
  creatorKey: string
  ratedIssues: CreatorIssueRow[]
  summaryRatingsCount: number
  headlineRoles: string[]
  ratingsPartial: boolean
  upcomingIssues: CreatorIssueRow[]
  summaryUpcomingCount: number
  upcomingPartial: boolean
  readUnratedIssues: CreatorIssueRow[]
  readUnratedPartial: boolean
  cardsByIssue: Map<number, IssueCard>
  showTeamChemistry: boolean
  onToggleTeamChemistry: () => void
  teamChemistry: CreatorTeamChemistryResponse | null | undefined
  teamChemistryError: boolean
  refetchTeamChemistry: () => void
  isError: boolean
  isFetchingMore: boolean
  hasMore: boolean
  loadMore: () => void
}) {
  return (
    <>
      {seriesGroups.length > 0 && (
        <section aria-labelledby="creator-series-heading" className="mt-6">
          <SectionHeading id="creator-series-heading">
            Series{seriesGroupsTotal > 0 ? ` (${seriesGroupsTotal})` : ''}
          </SectionHeading>
          <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            All verified credits, including roles outside the headline set. Series counts and
            averages can exceed the headline-only Rated list.
          </p>
          {!seriesGroupsComplete && (
            <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
              Showing the most-rated series first. The real counts may be higher.
            </p>
          )}
          <ul className="mt-2 grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
            {seriesGroups.map((group) => (
              <SeriesGroupRow key={group.series_key} group={group} creatorKey={creatorKey} />
            ))}
          </ul>
        </section>
      )}

      <div className="mt-6 grid grid-cols-1 items-start gap-6 lg:grid-cols-2">
        <section aria-labelledby="creator-rated-heading" className="min-w-0">
          <SectionHeading id="creator-rated-heading">
            Rated{summaryRatingsCount > 0 ? ` (${summaryRatingsCount})` : ''}
          </SectionHeading>
          <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            Headline roles only
            {headlineRoles.length > 0 ? `: ${headlineRoles.join(', ')}` : ''}. Each issue counts
            once in this list and the rating distribution, so a non-headline credit can appear in
            a series group without appearing here.
          </p>
          {ratingsPartial && (
            <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
              This list is incomplete because some rated issues are still missing creator info.
            </p>
          )}
          {ratedIssues.length > 0 ? (
            <ul className="mt-2 space-y-2">
              {ratedIssues.map((row) => (
                <IssueRow key={row.issue_id} row={row} showRating />
              ))}
            </ul>
          ) : (
            <p className="mt-2 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
              Nothing rated for this creator yet.
            </p>
          )}
        </section>

        <section aria-labelledby="creator-upcoming-heading" className="min-w-0">
          <SectionHeading id="creator-upcoming-heading">
            Upcoming in ComicPile{summaryUpcomingCount > 0 ? ` (${summaryUpcomingCount})` : ''}
          </SectionHeading>
          {upcomingPartial && (
            <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
              Only unread issues already in your ComicPile are shown; some are still missing creator info, so this list is incomplete.
            </p>
          )}
          {upcomingIssues.length > 0 ? (
            <IssueList rows={upcomingIssues} cardsByIssue={cardsByIssue} status="unread" showRating={false} />
          ) : (
            <p className="mt-2 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
              Nothing coming up for this creator in your pile.
            </p>
          )}
        </section>
      </div>

      {readUnratedIssues.length > 0 && (
        <section aria-labelledby="creator-read-unrated-heading" className="mt-6">
          <SectionHeading id="creator-read-unrated-heading">
            Read, not rated ({readUnratedIssues.length})
          </SectionHeading>
          {readUnratedPartial && (
            <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
              This list is incomplete because some read issues are still missing creator info.
            </p>
          )}
          <IssueList rows={readUnratedIssues} cardsByIssue={cardsByIssue} status="read" showRating={false} />
        </section>
      )}

      <button
        type="button"
        onClick={onToggleTeamChemistry}
        aria-expanded={showTeamChemistry}
        className="mt-6 min-h-10 rounded-lg border px-4 py-2 text-sm font-semibold"
        style={{ borderColor: 'var(--theme-border)', color: 'var(--theme-text-primary)' }}
      >
        {showTeamChemistry ? 'Hide team chemistry' : 'Show team chemistry'}
      </button>
      {showTeamChemistry && teamChemistry && (
        <CreatorTeamChemistrySection data={teamChemistry} forCreatorKey={creatorKey ?? null} />
      )}
      {showTeamChemistry && teamChemistryError && (
        <p role="alert" className="mt-6 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          Could not load team chemistry for this creator. Your ratings are unchanged.
          <button
            type="button"
            onClick={refetchTeamChemistry}
            className="ml-2 underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            style={{ color: 'var(--theme-text-primary)' }}
          >
            Try again
          </button>
        </p>
      )}

      {isError && (
        <p role="alert" className="mt-4 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          Could not load more creator details. Your loaded comics are still shown. Please try again.
        </p>
      )}
      {hasMore && (
        <button
          type="button"
          onClick={loadMore}
          disabled={isFetchingMore}
          className="mt-6 min-h-11 w-full rounded-xl border px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-60 sm:w-auto"
          style={{ borderColor: 'var(--theme-border)', color: 'var(--theme-text-primary)' }}
        >
          {isFetchingMore ? 'Loading more…' : 'Load more'}
        </button>
      )}
    </>
  )
}
