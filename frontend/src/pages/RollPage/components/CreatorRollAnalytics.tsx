import { useMemo, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router-dom'
import { creatorsApi, type CreatorIssueInsight } from '../../../services/api-creators'
import { canonicalCreatorKey } from '../../../hooks/useCreatorSummaries'
import { useIssueCards, indexIssueCards } from '../../../hooks/useIssueCards'
import { useCreatorTeamChemistry } from '../../../hooks/useCreatorTeamChemistry'
import CompactIssueCardTrigger from '../../../components/CompactIssueCardTrigger'
import type { ComicVineCreator } from '../../../services/api-comicvine'
import type { CreatorSummariesResponse } from '../../../services/creatorsApi'
import { creatorKeyFor, creatorRoutePath } from '../../../utils/creatorKey'
import { queryKeys } from '../../../query/queryKeys'
import { threadIssueRoutePath } from '../../../utils/threadRoutes'

type SummaryItem = CreatorSummariesResponse['summaries'][string]
type Coverage = CreatorSummariesResponse['coverage']

interface Props {
  creators: ComicVineCreator[]
  summaries: Record<string, SummaryItem>
  coverage: Coverage | null
  currentIssueId: number | null | undefined
}

function formatRating(value: number): string {
  const normalized = parseFloat(value.toFixed(2))
  return Number.isFinite(normalized) ? String(normalized) : String(value)
}

function CreatorExamples({
  creatorKey,
  currentIssueId,
}: {
  creatorKey: string
  currentIssueId: number | null | undefined
}) {
  const { data, isPending, isError } = useQuery({
    queryKey: queryKeys.creator.detail(creatorKey, { limit: 1 }),
    queryFn: () => creatorsApi.getDetail(creatorKey, { limit: 1 }),
    staleTime: 5 * 60 * 1000,
  })

  const examples = useMemo(() => {
    const highest: CreatorIssueInsight[] = data?.insights?.highest_rated_issues ?? []
    const seen = new Set<number>()
    const out: CreatorIssueInsight[] = []
    for (const issue of highest) {
      if (currentIssueId != null && issue.issue_id === currentIssueId) continue
      if (seen.has(issue.issue_id)) continue
      seen.add(issue.issue_id)
      out.push(issue)
      if (out.length >= 5) break
    }
    return out
  }, [data, currentIssueId])

  const cards = useIssueCards(examples.map((issue) => issue.issue_id), { enabled: examples.length > 0 })
  const cardsByIssue = indexIssueCards(cards.data)

  if (isPending) {
    return <p className="text-[10px] text-[var(--theme-text-dim)]" role="status">Loading examples…</p>
  }
  if (isError) {
    return <p className="text-[10px] text-[var(--theme-text-dim)]">Could not load examples.</p>
  }
  if (examples.length === 0) {
    return <p className="text-[10px] text-[var(--theme-text-dim)]">No other rated comics yet.</p>
  }

  return (
    <ul className="space-y-1.5" aria-label="Highest rated other comics by this creator">
      {examples.map((issue) => (
        <li key={issue.issue_id} className="min-w-0">
          <CompactIssueCardTrigger
            issueId={issue.issue_id}
            card={cardsByIssue.get(issue.issue_id)}
            threadTitle={issue.thread_title}
            issueNumber={issue.issue_number}
            status="read"
            rating={issue.effective_rating}
          />
          <div className="mt-0.5 flex flex-wrap items-center gap-2 pl-1 text-[10px] text-[var(--theme-text-muted)]">
            <span aria-label={`Rated ${formatRating(issue.effective_rating)} out of 5`}>
              ★ {formatRating(issue.effective_rating)}
            </span>
            <Link
              to={threadIssueRoutePath(issue.thread_id, issue.issue_id)}
              className="underline hover:text-[var(--theme-comic-accent)] focus:ring-2 focus:ring-[var(--theme-focus-ring)] rounded"
            >
              Open details
            </Link>
          </div>
        </li>
      ))}
    </ul>
  )
}

function TeamChemistryPanel({ creatorKeys }: { creatorKeys: string[] }) {
  const [open, setOpen] = useState(false)
  const { data, isPending, isError } = useCreatorTeamChemistry(open)

  const pairs = useMemo(() => {
    if (!data) return []
    const keySet = new Set(creatorKeys)
    return data.pairs.filter((pair) => {
      if (pair.shared_rated_issue_count < data.min_shared_team_sample) return false
      const pairKeys = pair.creators.map((creator) => creator.canonical_creator_key)
      return pairKeys.length === 2 && pairKeys.every((key) => keySet.has(key))
    })
  }, [data, creatorKeys])

  return (
    <div className="mt-2 space-y-1">
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        className="inline-flex min-h-6 items-center text-[10px] font-bold text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] focus:ring-2 focus:ring-[var(--theme-focus-ring)] rounded"
        aria-expanded={open}
      >
        {open ? 'Hide collaboration' : 'Show collaboration on this issue'}
      </button>
      {open && isPending && <p className="text-[10px] text-[var(--theme-text-dim)]" role="status">Loading collaboration…</p>}
      {open && isError && <p className="text-[10px] text-[var(--theme-text-dim)]">Could not load collaboration.</p>}
      {open && !isPending && !isError && pairs.length === 0 && (
        <p className="text-[10px] text-[var(--theme-text-dim)]">No qualifying shared rating history for this pairing yet.</p>
      )}
      {open && pairs.length > 0 && (
        <ul className="space-y-1" aria-label="Shared creator collaboration ratings">
          {pairs.map((pair) => (
            <li key={pair.pair_key} className="text-[10px] text-[var(--theme-text-muted)]">
              <span className="font-semibold text-[var(--theme-text-primary)]">
                {pair.creators.map((creator) => creator.display_name).join(' + ')}
              </span>
              {pair.shared_average_rating != null ? (
                <span> · ★ {formatRating(pair.shared_average_rating)} avg</span>
              ) : null}
              <span> · {pair.shared_rated_issue_count} shared rated {pair.shared_rated_issue_count === 1 ? 'issue' : 'issues'}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

export function CreatorRollAnalytics({ creators, summaries, coverage, currentIssueId }: Props) {
  const [expanded, setExpanded] = useState<Record<string, boolean>>({})

  const stableCreatorKeys = useMemo(() => {
    const seen = new Set<string>()
    const keys: string[] = []
    for (const creator of creators) {
      if (creator.creator_id == null) continue
      const key = canonicalCreatorKey(creator.creator_id)
      if (!seen.has(key)) {
        seen.add(key)
        keys.push(key)
      }
    }
    return keys
  }, [creators])

  return (
    <div className="space-y-1">
      {creators.map((creator, index) => {
        const stableKey = creator.creator_id != null ? canonicalCreatorKey(creator.creator_id) : null
        const summary = stableKey ? summaries[stableKey] : undefined
        const hasRatedStats = summary != null
        const upcomingVisible =
          summary != null &&
          coverage != null &&
          (coverage.upcoming_complete || summary.upcoming_count > 0)
        const readUnratedVisible = summary != null && summary.read_unrated_count > 0
        const readUnratedPartial = summary != null && coverage != null && !coverage.read_unrated_complete
        const isExpanded = stableKey ? (expanded[stableKey] ?? false) : false
        const routeKey = creatorKeyFor(creator)

        return (
          <div
            key={`${creator.name}-${index}`}
            data-testid="creator-row"
            className="flex flex-col gap-0.5 py-1 border-b border-[var(--theme-border)] last:border-none flex-wrap break-words min-w-0"
          >
            <div className="flex items-baseline gap-x-1.5 min-w-0">
              {routeKey ? (
                <Link
                  to={creatorRoutePath(routeKey)}
                  className="font-bold text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] break-words min-w-0 rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                  aria-label={`View creator ${creator.name}`}
                >
                  {creator.name}
                </Link>
              ) : (
                <span className="font-bold text-[var(--theme-text-primary)] break-words min-w-0">{creator.name}</span>
              )}
              {creator.roles.length > 0 && (
                <span className="text-[var(--theme-text-dim)] text-[11px] break-words min-w-0">
                  {creator.roles.join(', ')}
                </span>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[10px] text-[var(--theme-text-muted)] min-w-0">
              {hasRatedStats && summary.average_rating != null ? (
                <>
                  <span
                    className="inline-flex items-center gap-0.5"
                    aria-label={`Average rating ${formatRating(summary.average_rating)} out of 5 from ${summary.ratings_count} ${summary.ratings_count === 1 ? 'rating' : 'ratings'}${coverage && !coverage.ratings_complete ? ', partial coverage — the real number may be higher' : ''}`}
                  >
                    <span aria-hidden="true" className="text-[var(--theme-comic-accent)]">★</span>
                    <span>{formatRating(summary.average_rating)}</span>
                  </span>
                  <span>
                    {summary.ratings_count}
                    {coverage && !coverage.ratings_complete && summary.ratings_count > 0 ? '+' : ''} rated
                  </span>
                </>
              ) : hasRatedStats ? (
                <span className="inline-flex items-center gap-0.5">0 rated</span>
              ) : null}
              {readUnratedVisible ? (
                <span
                  aria-label={readUnratedPartial
                    ? `At least ${summary!.read_unrated_count} read, unrated, partial coverage`
                    : `${summary!.read_unrated_count} read, unrated`}
                >
                  {summary!.read_unrated_count}{readUnratedPartial && summary!.read_unrated_count > 0 ? '+' : ''} read, unrated
                </span>
              ) : null}
              {upcomingVisible ? (
                <span
                  className="inline-flex items-center gap-0.5"
                  aria-label={coverage!.upcoming_complete ? `${summary!.upcoming_count} unread` : `At least ${summary!.upcoming_count} unread, partial coverage`}
                >
                  {summary!.upcoming_count}{coverage && !coverage.upcoming_complete && summary!.upcoming_count > 0 ? '+' : ''} unread
                </span>
              ) : null}
            </div>
            {stableKey && summary != null && summary.ratings_count > 0 && (
              <div className="mt-1">
                <button
                  type="button"
                  onClick={() => setExpanded((prev) => ({ ...prev, [stableKey]: !prev[stableKey] }))}
                  className="inline-flex min-h-6 items-center text-[10px] font-bold text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] focus:ring-2 focus:ring-[var(--theme-focus-ring)] rounded"
                  aria-expanded={isExpanded}
                  aria-label={`${isExpanded ? 'Hide' : 'Show'} other comics rated by ${creator.name}`}
                >
                  {isExpanded ? 'Hide other rated comics' : 'Other comics you rated'}
                </button>
                {isExpanded && (
                  <div className="mt-1 pl-2 border-l border-[var(--theme-border)]">
                    <CreatorExamples creatorKey={stableKey} currentIssueId={currentIssueId} />
                  </div>
                )}
              </div>
            )}
          </div>
        )
      })}
      {stableCreatorKeys.length >= 2 && <TeamChemistryPanel creatorKeys={stableCreatorKeys} />}
    </div>
  )
}
