import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'
import { ComicIssueCard, ComicIssueCover, ComicIssueIdentity } from './ComicIssueCard'
import CompactIssueCardTrigger from './CompactIssueCardTrigger'
import { TagSection } from './Tags/TagSection'
import ComicIssueMappingAction from './ComicIssueMappingAction'
import { invalidateIssueCards } from '../query/cacheEffects'
import type { IssueCard } from '../services/issueCardsApi'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import { useComicVineIssueIntelligence } from '../hooks/useComicVineIssueIntelligence'
import { issuesApi } from '../services/api-issues'
import { queryKeys } from '../query/queryKeys'
import { getApiErrorDetail } from '../utils/apiError'
import type { Issue } from '../types'

interface DirectReadIssuePanelProps {
  threadId: number
  threadTitle: string
  /** Exact issue already presented by Roll, when one is known. */
  preferredIssueId?: number | null
  /** Counter-based legacy series can have unread comics but no Issue rows. */
  issuesRemaining?: number | null
  onMigrate?: () => void
  renderEditor?: (issue: Issue, card: IssueCard | null, setBusy: (busy: boolean) => void) => ReactNode
  onCancel?: () => void
}

/**
 * Exact-owned-issue manual reading, shared by Queue and Roll.
 *
 * Opening this panel and choosing an issue perform only authenticated reads.
 * Neither the next-unread lookup nor the optional all-issues picker checks
 * automatic Roll eligibility. ComicIssueCard Save writes through the
 * owner-scoped, idempotent Rust v2 direct command, which never creates or
 * consumes a pending random Roll offer. The reused provider and tag detail
 * components retain their own explicit edit actions; none run on open.
 *
 * The selected issue opens the same provider details a completed roll shows
 * (cover, summary, creators with roles, story arcs) plus that exact issue's
 * tags, so mappings and credits can be inspected without rolling first (#5751).
 */
export function DirectReadIssuePanel({
  threadId,
  threadTitle,
  preferredIssueId,
  issuesRemaining,
  onMigrate,
  renderEditor,
  onCancel,
}: DirectReadIssuePanelProps) {
  const [selectedIssue, setSelectedIssue] = useState<Issue | null>(null)
  const [browseOpen, setBrowseOpen] = useState(false)
  const [editorBusy, setEditorBusy] = useState(false)

  const nextUnread = useQuery({
    queryKey: queryKeys.thread.nextUnreadIssue(threadId),
    queryFn: async () => {
      const response = await issuesApi.list(threadId, { status: 'unread', page_size: 1 })
      return response.issues[0] ?? null
    },
    enabled: preferredIssueId == null,
    retry: false,
  })
  const preferredIssue = useQuery({
    queryKey: queryKeys.thread.manualIssue(preferredIssueId ?? 0),
    queryFn: () => {
      if (preferredIssueId == null) throw new Error('An exact issue ID is required')
      return issuesApi.get(preferredIssueId)
    },
    enabled: preferredIssueId != null,
    retry: false,
  })
  const initialIssue = preferredIssueId == null ? nextUnread.data : preferredIssue.data

  // Pin the exact issue once resolved. A successful Save may change the
  // server's "next unread" projection, but cannot silently switch this editor
  // to a different comic while the reader is still looking at it.
  useEffect(() => {
    if (initialIssue && selectedIssue == null) setSelectedIssue(initialIssue)
  }, [initialIssue, selectedIssue])

  // Browse is opt-in and paginated; opening dozens of Queue rows must never
  // fetch a whole library or start one request per owned issue.
  const browseCollection = useInfiniteCollection<Issue, Awaited<ReturnType<typeof issuesApi.list>>>({
    queryKey: queryKeys.thread.directReadBrowse(threadId),
    // SAFETY: the issue cursor is a nullable string; the first page has no cursor.
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => issuesApi.list(threadId, {
      page_size: 50,
      page_token: pageParam ?? undefined,
    }),
    getNextPageParam: (lastPage) => lastPage.next_page_token ?? undefined,
    selectPage: (page) => page.issues,
    enabled: browseOpen,
    retry: false,
  })
  // A next-page append keeps the already-rendered choices on screen, so it is
  // not an initial load for this panel's status copy.
  const browse = {
    ...browseCollection,
    isPending: browseCollection.isInitialLoading,
  }
  const issue = selectedIssue ?? initialIssue ?? null
  const cards = useIssueCards(issue ? [issue.id] : [], { enabled: issue != null })
  const card = cards.data?.find((item) => item.issue_id === issue?.id) ?? null
  // ComicIdentity owns the provider-art request. Share its query here only to
  // decide whether the action card must retain a local/No Cover placeholder
  // when provider details are absent or fail; React Query deduplicates the read.
  const intelligence = useComicVineIssueIntelligence(issue?.id)
  const wrongThread = issue != null && issue.thread_id !== threadId
  // A previously read issue's rating is only available in the authoritative
  // card projection. Opening Edit rating before that fetch resolves would
  // default to 3.5 and silently overwrite a saved rating. Unread issue cards
  // remain usable when optional metadata/cover lookups fail.
  const canShowEditor = issue?.status !== 'read' || card != null
  const lookup = preferredIssueId == null ? nextUnread : preferredIssue
  const choices = useMemo(
    () => browse.data?.pages.flatMap((page) => page.issues) ?? [],
    [browse.data],
  )
  // The opt-in picker lists exact owned issues too. One bounded batch serves
  // all visible choices; collapsed rows issue no provider or card request.
  const browseIssueIds = useMemo(() => choices.map((candidate) => candidate.id), [choices])
  const browseCards = useIssueCards(browseIssueIds, { enabled: browseOpen })
  const browseCardsByIssue = useMemo(
    () => indexIssueCards(browseCards.data),
    [browseCards.data],
  )
  const queryClient = useQueryClient()
  const metadata = intelligence.metadata
  const resolvedTitle = card?.thread_title || threadTitle
  const resolvedNumber = issue ? (card?.issue_number || String(issue.issue_number)) : ''
  const resolvedAlias = card?.issue_number_alias ?? null
  const resolvedStatus = (card?.status ?? issue?.status ?? 'unread') === 'read' ? 'read' : 'unread'
  const resolvedRating = card?.rating ?? null
  const coverImageUrl = card?.cover_image_url ?? metadata?.image_url ?? null
  const seriesName = metadata?.series_name || resolvedTitle
  const issueTitle = metadata?.name || null
  const creators = metadata?.creators ?? []
  const hasPersonalActivity = resolvedStatus === 'read' || resolvedRating != null

  return (
    <section className="relative space-y-3" data-testid="direct-read-issue-panel">
      <p className="text-xs text-[var(--theme-text-muted)]">
        Choose an owned issue to read or rate. Automatic Roll prerequisites are advisory only.
        Nothing is saved until you select Save; your pending Roll and die are preserved.
      </p>
      {lookup.isPending && !selectedIssue && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading exact issue…</p>
      )}
      {lookup.isError && !selectedIssue && (
        <div role="alert" className="space-y-2 text-sm text-[var(--theme-danger)]">
          <p>Could not load the owned issue: {getApiErrorDetail(lookup.error)}</p>
          <button type="button" onClick={() => void lookup.refetch()} className="min-h-11 font-bold underline">
            Retry issue lookup
          </button>
        </div>
      )}
      {wrongThread && (
        <p role="alert" className="text-sm text-[var(--theme-danger)]">
          This issue does not belong to the selected series.
        </p>
      )}
      {issue && !wrongThread && (
        <>
          {cards.isError && (
            <p role="alert" className="text-xs text-[var(--theme-danger)]">
              Cover and rating details are unavailable: {getApiErrorDetail(cards.error)}
              <button type="button" onClick={() => void cards.refetch()} className="ml-2 min-h-9 font-bold underline">
                Retry details
              </button>
            </p>
          )}
          {!canShowEditor && (
            <p role="status" className="text-sm text-[var(--theme-text-muted)]">
              {cards.isFetching
                ? 'Loading the saved rating before editing…'
                : 'Saved rating details are unavailable. Retry details before editing.'}
            </p>
          )}
          {renderEditor ? (canShowEditor && renderEditor(issue, card, setEditorBusy)) : (
          <div className="space-y-4" data-testid="direct-read-comic-details">
            {/* Cover-forward exact-issue detail: title first on mobile, fixed-ratio
                cover left on desktop, actions/details right. Provider details and
                tags remain independent of the saved-rating projection (#5751). */}
            <div className="grid gap-4 md:grid-cols-[minmax(10rem,14rem)_minmax(0,1fr)] md:items-start">
              <div className="order-2 md:order-1 md:row-span-2">
                <div className="mx-auto w-full max-w-[14rem] md:max-w-none" data-testid="direct-read-issue-cover">
                  <ComicIssueCover
                    coverImageUrl={coverImageUrl}
                    issueId={issue.id}
                    threadTitle={resolvedTitle}
                    issueNumber={resolvedNumber}
                    variant="featured"
                    frameClassName="w-full"
                    frameStyle={{ aspectRatio: '2 / 3' }}
                  />
                </div>
              </div>

              <div className="order-1 min-w-0 space-y-1 md:order-2">
                <p className="text-[11px] font-bold uppercase tracking-wide text-[var(--theme-text-muted)]" data-testid="direct-read-series-publisher">
                  {seriesName}
                  {metadata?.issue_number ? ` · #${metadata.issue_number}` : ''}
                </p>
                <h2 className="text-xl font-black leading-tight text-[var(--theme-text-primary)]" data-testid="direct-read-issue-title">
                  {issueTitle || `${resolvedTitle} #${resolvedNumber}`}
                </h2>
                {metadata.description && (
                  <details
                    className="group space-y-2"
                    {...(isDesktop ? { open: true } : {})}
                  >
                    <summary className="flex items-center gap-2 cursor-pointer list-none focus:ring-2 focus:ring-[var(--theme-focus-ring)] rounded-lg p-2 hover:bg-[var(--theme-bg-hover)] transition-colors">
                      <span className="text-sm font-semibold text-[var(--theme-text-muted)]">Summary</span>
                      <span className="text-[var(--theme-text-dim)] group-open:rotate-180 transition-transform" aria-hidden="true">⌄</span>
                    </summary>
                    <div
                      data-testid="comic-summary"
                      className="pl-6 pr-2 pb-2 text-xs leading-relaxed text-[var(--theme-text-primary)] border-l border-[var(--theme-border)]"
                    >
                      {metadata.description}
                    </div>
                  </details>
                )}
                <ComicIssueIdentity
                  threadTitle={resolvedTitle}
                  issueNumber={resolvedNumber}
                  issueNumberAlias={resolvedAlias}
                  status={resolvedStatus}
                  rating={resolvedRating}
                  variant="standard"
                />
              </div>

              <div className="order-3 min-w-0 space-y-4 md:order-3">

                {canShowEditor && (
                  <div className="min-w-0" data-testid="direct-read-issue-actions">
                    <ComicIssueCard
                      key={issue.id}
                      issueId={issue.id}
                      card={card}
                      threadTitle={threadTitle}
                      issueNumber={String(issue.issue_number)}
                      status={issue.status}
                      variant="compact"
                      showCover={false}
                      showMapping={false}
                    />
                  </div>
                )}

                <section className="space-y-2" aria-label="Credits" data-testid="direct-read-issue-credits">
                  <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">Credits</h3>
                  {intelligence.isError ? (
                    <div role="alert" className="space-y-2 text-sm">
                      <p className="text-[var(--theme-error)]">
                        Could not load comic details{intelligence.error ? `: ${intelligence.error.message}` : '.'}
                      </p>
                      <button
                        type="button"
                        onClick={() => void intelligence.refetch()}
                        className="min-h-11 rounded-lg px-3 font-bold text-[var(--theme-primary-action)] hover:underline"
                      >
                        Retry comic details
                      </button>
                    </div>
                  ) : intelligence.isLoading ? (
                    <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading credits…</p>
                  ) : creators.length > 0 ? (
                    <ul className="space-y-1">
                      {creators.map((creator) => (
                        <li key={`${creator.creator_id ?? creator.name}-${creator.roles.join(',')}`} className="text-sm text-[var(--theme-text-primary)]">
                          <span className="font-semibold">{creator.name}</span>
                          {creator.roles.length > 0 && (
                            <span className="text-[var(--theme-text-muted)]"> — <span>{creator.roles.join(', ')}</span></span>
                          )}
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p className="text-sm text-[var(--theme-text-muted)]">No credits available.</p>
                  )}
                </section>

                <section className="space-y-2" aria-label="History and ratings" data-testid="direct-read-issue-history">
                  <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">History and ratings</h3>
                  {cards.isError ? (
                    <p className="text-sm text-[var(--theme-text-muted)]">
                      History unavailable: {getApiErrorDetail(cards.error)}
                    </p>
                  ) : cards.isPending && issue.status === 'read' ? (
                    <p className="text-sm text-[var(--theme-text-muted)]">Loading personal history…</p>
                  ) : hasPersonalActivity ? (
                    <dl className="space-y-1 text-sm">
                      <div className="flex gap-2">
                        <dt className="text-[var(--theme-text-muted)]">Status</dt>
                        <dd className="font-semibold text-[var(--theme-text-primary)]">{resolvedStatus === 'read' ? 'Read' : 'Unread'}</dd>
                      </div>
                      <div className="flex gap-2">
                        <dt className="text-[var(--theme-text-muted)]">Rating</dt>
                        <dd className="font-semibold text-[var(--theme-text-primary)]">{resolvedRating != null ? String(resolvedRating) : 'Not rated'}</dd>
                      </div>
                    </dl>
                  ) : (
                    <p className="text-sm text-[var(--theme-text-muted)]">No personal reading activity yet.</p>
                  )}
                </section>

                <section className="space-y-2" aria-label="Mapping" data-testid="direct-read-issue-mapping">
                  <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">Mapping</h3>
                  <ComicIssueMappingAction
                    issueId={issue.id}
                    threadTitle={resolvedTitle}
                    issueNumber={resolvedNumber}
                    issueNumberAlias={resolvedAlias}
                    providerIssueNumber={card?.provider_issue_number ?? null}
                    initialIdentity={card ? {
                      issue_id: card.issue_id,
                      thread_id: card.thread_id,
                      thread_title: card.thread_title || threadTitle,
                      has_confirmed_identity: card.has_confirmed_identity,
                      comicvine_issue_id: card.comicvine_issue_id ?? null,
                      confirmed_mappings: [],
                      candidate_mappings: [],
                      has_unresolved: !card.has_confirmed_identity && !['unmapped', 'none'].includes(card.mapping_state.trim().toLowerCase()),
                    } : undefined}
                    fetchEnabled={card != null}
                    isOwned
                    compact={false}
                    coverMissing={card != null ? card.has_confirmed_identity && !card.cover_image_url : undefined}
                    onMapped={() => invalidateIssueCards(queryClient)}
                  />
                </section>

                <div className="min-w-0" data-testid="direct-read-issue-tags">
                  <TagSection
                    targetType="Issue"
                    targetId={issue.id}
                    targetLabel={`${threadTitle} #${issue.issue_number}`}
                  />
                </div>
              </div>
            </div>
          </div>
          )}
        </>
      )}
      {!lookup.isPending && !lookup.isError && !issue && (
        onMigrate && (issuesRemaining == null || issuesRemaining > 0) ? (
          <div role="status" className="space-y-2 text-sm text-[var(--theme-text-muted)]">
            <p>
              {issuesRemaining != null
                ? `This series has ${issuesRemaining} unread ${issuesRemaining === 1 ? 'comic' : 'comics'} but no individually tracked unread issue.`
                : 'No unread issue is individually tracked for this series.'}
              {' '}Set up issue tracking to read it directly.
            </p>
            <button
              type="button"
              onClick={() => onMigrate()}
              className="min-h-11 rounded-lg px-3 font-bold text-[var(--theme-primary-action)] hover:underline"
            >
              Set up issue tracking
            </button>
          </div>
        ) : (
          <p role="status" className="text-sm text-[var(--theme-text-muted)]">
            No unread tracked issue remains. You can browse previously read issues below.
          </p>
        )
      )}
      {onCancel && (!issue || wrongThread || !canShowEditor) && (
        <button type="button" onClick={onCancel} className="min-h-11 rounded-lg px-3 font-bold">Cancel reading</button>
      )}
      <fieldset disabled={editorBusy} className="min-w-0 space-y-2">
      <button
        type="button"
        aria-expanded={browseOpen}
        onClick={() => setBrowseOpen((open) => !open)}
        className="min-h-11 rounded-lg px-3 text-sm font-bold text-[var(--theme-primary-action)] hover:underline"
      >
        {browseOpen ? 'Hide issue picker' : 'Choose another owned issue'}
      </button>
      {browseOpen && (
        <div className="space-y-2" data-testid="direct-read-issue-picker">
          {browse.isPending && <p role="status">Loading owned issues…</p>}
          {browse.isError && (
            <p role="alert" className="text-sm text-[var(--theme-danger)]">
              Unable to list issues: {getApiErrorDetail(browse.error)}
              <button type="button" onClick={() => void browse.refetch()} className="ml-2 font-bold underline">
                Retry
              </button>
            </p>
          )}
          <div className="max-h-64 space-y-1 overflow-y-auto" role="group" aria-label="Owned issues">
            {choices.map((candidate) => (
              <div
                key={candidate.id}
                className="space-y-1 rounded-lg border border-[var(--theme-border)] px-3 py-2"
              >
                <button
                  type="button"
                  onClick={() => {
                    setSelectedIssue(candidate)
                    setBrowseOpen(false)
                  }}
                  className="block min-h-11 w-full text-left text-sm hover:bg-[var(--theme-bg-hover)]"
                >
                  {threadTitle} #{candidate.issue_number} ({candidate.status})
                </button>
                {Number.isInteger(candidate.id) && candidate.id > 0 ? (
                <CompactIssueCardTrigger
                  issueId={candidate.id}
                  threadTitle={threadTitle}
                  issueNumber={String(candidate.issue_number)}
                  status={candidate.status === 'read' ? 'read' : 'unread'}
                  card={browseCardsByIssue.get(candidate.id) ?? null}
                  hideTitle
                />
                ) : null}
              </div>
            ))}
          </div>
          {browse.hasNextPage && (
            <button
              type="button"
              disabled={browse.isFetchingNextPage}
              onClick={() => void browse.fetchNextPage()}
              className="min-h-11 font-bold text-[var(--theme-primary-action)] disabled:opacity-50"
            >
              {browse.isFetchingNextPage ? 'Loading…' : 'Load more issues'}
            </button>
          )}
        </div>
      )}
      </fieldset>
    </section>
  )
}
