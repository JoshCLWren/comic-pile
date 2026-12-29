import { PublishingRunToggle } from '../../components/PublishingRunToggle'
import { ReadingGraphProblemCard } from '../../components/ReadingGraphProblemCard'
import { useThreadBlockingInfo } from '../../hooks/useDependencies'
import { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import { useEffect, useId, useMemo, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { useLocation, useNavigate, useParams } from 'react-router-dom'
import LoadingSpinner from '../../components/LoadingSpinner'
import { useThread, useUpdateThread } from '../../hooks/useThread'
import { useConnectedThreads } from '../../hooks/useReaderContext'
import { useThreadIssuePages } from '../../hooks/useThreadIssues'
import { useThreadIssueCreators } from '../../hooks/useThreadIssueCreators'
import { useEffectiveTags, useThreadIssuesEffectiveTags } from '../../hooks/useTags'
import { invalidateAfterDependencyChange } from '../../query/cacheEffects'
import { getApiErrorDetail } from '../../utils/apiError'
import { evaluateReadingProgress } from '../../utils/readingProgress'
import { parseRequestedIssueId } from '../../utils/threadRoutes'
import { getManualCreatorCreditList } from '../../types'
import DependencyBuilder from '../../components/DependencyBuilder'
import SeriesDetailHero from '../SeriesDetailHero'
import { TagChips } from '../../components/Tags/TagChips'
import { TagEditor } from '../../components/Tags/TagEditor'
import type { IssueToggleListHandle } from '../QueuePage/IssueToggleList'
import { indexIssueCards, useIssueCards } from '../../hooks/useIssueCards'
import {
  getHeroCoverImageUrl,
  getHeroFallbackIssueIds,
  getHeroIssueCardIds,
} from '../thread-detail/heroCover'
import {
  TAG_EDITOR_QUERY_PARAM,
  TAG_EDITOR_THREAD,
  tagEditorSearch,
} from '../../components/Tags/sourceNavigation'
import { DiscardEditsModal } from './DiscardEditsModal'
import { NextIssueAvailabilitySection } from './NextIssueAvailabilitySection'
import { ThreadDependenciesPanel } from './ThreadDependenciesPanel'
import { ThreadEditModal } from './ThreadEditModal'
import { ThreadIssuesPanel } from './ThreadIssuesPanel'
import { useArrivalReset, useDeepLinkArrival, useViewFocusRefresh } from './useThreadArrival'
import { useThreadEditForm } from './useThreadEditForm'

export default function ThreadDetailView() {
  const { id } = useParams<{ id: string }>()
  const location = useLocation()
  const navigate = useNavigate()
  const client = useQueryClient()
  const updateMutation = useUpdateThread()
  const issueToggleListRef = useRef<IssueToggleListHandle>(null)

  // Normalize malformed ids (non-numeric, fractional, or non-positive) to null
  // so the view renders "Series not found" instead of stalling on the loading
  // spinner: the thread/connected/issues hooks stay disabled with no error.
  const parsedThreadId = id ? Number(id) : NaN
  const threadId =
    Number.isInteger(parsedThreadId) && parsedThreadId > 0 ? parsedThreadId : null

  // Inherited-source links arrive as `/thread/<id>?tagEditor=thread`. The
  // standalone series tag editor is retired: this now opens the canonical
  // Edit Series workflow, whose Tags section owns series assignments (#8260).
  const threadTagEditorRequested =
    new URLSearchParams(location.search).get(TAG_EDITOR_QUERY_PARAM) ===
    TAG_EDITOR_THREAD

  const boundaryQuery = useReadingBoundaries(threadId ? [threadId] : [])
  // Canonical explanations are only produced while the evaluator is enabled.
  // Default deployments get `state: "unavailable"` for every series, so the
  // server's legacy availability batch stays the fallback source of the next
  // issue and its named blockers (#4025).
  const canonicalBoundaryUnavailable =
    threadId !== null &&
    !boundaryQuery.isPending &&
    !boundaryQuery.isError &&
    (boundaryQuery.data?.evaluator === 'unavailable' ||
      boundaryQuery.data?.threads[threadId]?.state === 'unavailable')
  const legacyBlockingInfo = useThreadBlockingInfo(canonicalBoundaryUnavailable ? threadId : null)
  const { data: thread, error: threadError, refetch } = useThread(threadId)
  const seriesTags = useEffectiveTags('Thread', thread?.id ?? null)
  const {
    connectedThreads,
    isPending: connectedPending,
    isError: connectedError,
  } = useConnectedThreads(threadId)

  // Malformed `?issue=` values collapse to 0 (plain thread navigation) so a
  // stale or hand-edited link cannot drive pagination toward an impossible row.
  const requestedIssueId = parseRequestedIssueId(location.search)
  const requestedIssueRaw = new URLSearchParams(location.search).get('issue')
  const hasIssueParam = requestedIssueRaw !== null && requestedIssueRaw !== ''
  const focusedIssueRef = useRef<number | null>(null)
  const [deepLinkNotice, setDeepLinkNotice] = useState<string | null>(null)
  const [issuesExpanded, setIssuesExpanded] = useState(requestedIssueId > 0)
  const [isDependencyOpen, setIsDependencyOpen] = useState(false)
  const editNotesId = useId()
  const dependencyLocationRef = useRef<string | null>(null)
  const openPrerequisites = new URLSearchParams(location.search).get('prerequisites') === '1'
  useEffect(() => {
    if (!thread || !openPrerequisites || dependencyLocationRef.current === location.key) return
    dependencyLocationRef.current = location.key
    setIsDependencyOpen(true)
  }, [thread, openPrerequisites, location.key])
  // Tag editing (issue #3032): one editor serves the thread and any single
  // issue, while bulk-select mode enables multi-select bulk add/remove.
  const [tagEditorIssue, setTagEditorIssue] = useState<{
    id: number
    issue_number: string
  } | null>(null)
  const [bulkSelectMode, setBulkSelectMode] = useState(false)
  const [selectedIssueIds, setSelectedIssueIds] = useState<Set<number>>(new Set())
  const [bulkNotice, setBulkNotice] = useState<string | null>(null)
  // The issue the current URL names (`?issue=<id>`), while it still holds focus.
  // Keeping this in React state lets the arrival highlight follow re-renders and
  // disappear on blur instead of leaving imperative styles on a detached node.
  const [deepLinkedIssueId, setDeepLinkedIssueId] = useState<number | null>(null)

  const noNextIssue = thread != null && thread.next_unread_issue_number === null
  // Load issues when expanded, or when the header needs a cover fallback for a
  // completed/no-next series (#6209): the hero must not show NO COVER when any
  // issue already has a resolvable cover.
  const issuesQuery = useThreadIssuePages(threadId, { enabled: issuesExpanded || noNextIssue })
  const issues = issuesQuery.issues
  // Row-level tag chips (issue #3422): one bulk read covers every visible
  // issue so rows render direct (solid) and inherited (dashed, read-only)
  // chips without opening an editor and without one request per issue.
  const rowTagsQuery = useThreadIssuesEffectiveTags(thread?.id ?? null, issuesExpanded)
  const rowTagsByIssueId = useMemo(() => {
    const entries = rowTagsQuery.data?.issues ?? []
    return new Map(entries.map((entry) => [entry.target_id, entry]))
  }, [rowTagsQuery.data])
  // Row-level creator credits (#3461): one bulk read covers every visible
  // issue so each row shows its own ComicVine creators (falling back to the
  // series' manual credits) without one provider request per issue.
  const issueCreatorsQuery = useThreadIssueCreators(threadId, issuesExpanded)
  const issuesTotal = issuesQuery.totalCount
  const issuesLoading = issuesQuery.isPending
  const issuesError = issuesQuery.isError
  const issuesLoaded = issuesQuery.pages.length > 0
  const nextPageToken = issuesQuery.nextPageToken
  // The Next Issue panel is visible before ISSUES expands. Its canonical
  // issue ID comes from the Rust reading-boundary projection, so fetch that
  // one card even while the list is collapsed. Once expanded, combine it with
  // visible issue IDs in the existing bounded batch, never one call per row.
  const nextBoundaryIssueId = threadId == null
    ? null
    : boundaryQuery.data?.threads[threadId]?.next?.issue.issue_id ?? null
  const visibleCardIds = issuesExpanded && !issuesError ? issues.map((issue) => issue.id) : []
  const heroFallbackIssueIds = getHeroFallbackIssueIds({ issuesExpanded, noNextIssue, issuesError, issues })
  const issueCardIds = getHeroIssueCardIds({ nextBoundaryIssueId, visibleCardIds, heroFallbackIssueIds })
  const issueCardsQuery = useIssueCards(
    issueCardIds,
    // The Next issue line renders the series title from these cards, so
    // they refresh on focus like the boundary query (#5486).
    { enabled: issueCardIds.length > 0, refetchOnWindowFocus: 'always' },
  )
  const cardsByIssue = indexIssueCards(issueCardsQuery.data)
  const heroCoverImageUrl = getHeroCoverImageUrl({ nextBoundaryIssueId, noNextIssue, issues, cardsByIssue })

  useArrivalReset({
    threadId,
    requestedIssueId,
    locationKey: location.key,
    hasIssueParam,
    focusedIssueRef,
    setIssuesExpanded,
    setDeepLinkedIssueId,
    setDeepLinkNotice,
    setBulkSelectMode,
    setSelectedIssueIds,
    setBulkNotice,
    setTagEditorIssue,
  })

  // A rename in another tab must be reconciled as soon as this view regains
  // focus. TanStack Query v5's focus manager only listens for
  // `visibilitychange`, so regaining a still-visible window (a `focus` with no
  // visibility change) would otherwise wait out the 30s staleTime. Listen for
  // both events and refresh only the sources this view renders; when the
  // visibilitychange path already started a fetch, TanStack joins it instead
  // of issuing a duplicate request.
  useViewFocusRefresh({
    threadId,
    canonicalBoundaryUnavailable,
    nextBoundaryIssueId,
    issuesExpanded,
    issuesError,
    refetch,
    refetchBoundaries: boundaryQuery.refetch,
    refetchLegacyBlockingInfo: legacyBlockingInfo.refetch,
    refetchIssueCards: issueCardsQuery.refetch,
  })

  useDeepLinkArrival({
    threadTagEditorRequested,
    issuesExpanded,
    requestedIssueId,
    hasIssueParam,
    locationKey: location.key,
    issuesQuery,
    focusedIssueRef,
    setDeepLinkedIssueId,
    setDeepLinkNotice,
  })

  function handleToggleBulkSelect() {
    setBulkSelectMode((previous) => {
      if (previous) setSelectedIssueIds(new Set())
      return !previous
    })
  }

  function handleToggleIssueSelection(issueId: number) {
    // A changed selection starts (or restarts) a bulk operation, so a notice
    // from the previous operation is stale. Clear it here rather than leaving
    // an old "Tagged ..." result on screen while the next add/remove runs or
    // fails (#3709).
    setBulkNotice(null)
    setSelectedIssueIds((previous) => {
      const next = new Set(previous)
      if (next.has(issueId)) {
        next.delete(issueId)
      } else {
        next.add(issueId)
      }
      return next
    })
  }

  const {
    isEditOpen,
    setIsEditOpen,
    editForm,
    setEditForm,
    editError,
    showDiscardPrompt,
    setShowDiscardPrompt,
    setHasPendingIssueEdits,
    handleEditSubmit,
    openEditModal,
    handleEditClose,
  } = useThreadEditForm({
    thread,
    locationState: location.state,
    updateMutation,
    client,
    issueToggleListRef,
    issuesLoaded,
    issuesQuery,
  })

  // An inherited-source deep link (`?tagEditor=thread`) opens the canonical
  // Edit Series workflow with its Tags section focused, then clears the param
  // so a refresh does not re-open the editor (#8260).
  const handledThreadTagEditorRef = useRef(false)
  useEffect(() => {
    if (!threadTagEditorRequested) {
      handledThreadTagEditorRef.current = false
      return
    }
    if (!thread || handledThreadTagEditorRef.current) return
    handledThreadTagEditorRef.current = true
    openEditModal()
    navigate({ search: tagEditorSearch(location.search, null) }, { replace: true })
  }, [threadTagEditorRequested, thread, openEditModal, navigate, location.search])

  function handleToggleIssues() {
    setIssuesExpanded((prev) => !prev)
  }

  function handleLoadMore() {
    if (thread && thread.total_issues !== null && nextPageToken) {
      void issuesQuery.fetchNextPage()
    }
  }


  if (threadId === null || !thread) {
    if (threadId !== null && !thread && !threadError) {
      return <LoadingSpinner fullScreen />
    }

    return (
      <div className="space-y-6 md:space-y-8 pb-20">
        <header className="cover-wall-backing px-2">
          <h1 className="mb-1 text-2xl font-black tracking-tighter text-[var(--theme-text-primary)] md:text-4xl">
            Series Details
          </h1>
          <p className="text-base font-semibold text-[var(--theme-text-dim)]">
            View series information
          </p>
        </header>
        <div className="text-center text-[var(--theme-text-dim)]">
          {threadError ? getApiErrorDetail(threadError) : 'Series not found'}
        </div>
      </div>
    )
  }

  const isMigrated = thread.total_issues !== null
  // The counter invariant is resolved once, in one shared place, so this page
  // can never print a percentage the counters do not support (#3595).
  const progress = evaluateReadingProgress(thread)
  // The cover-led hero already shows the shared progress bar for a known
  // series; keep the legacy panel only for the inconsistent counters, whose
  // explanation has no hero equivalent (#6033 review).
  const showLegacyProgressPanel = progress.status === 'inconsistent'
  const seriesCreatorCredits = getManualCreatorCreditList(thread)
  const issueCreatorsByIssueId = issueCreatorsQuery.creatorsByIssueId

  return (
    <div className="space-y-6 md:space-y-8 pb-20">
      {/* Cover-led header (#6033/#6209): next unread issue cover, or any issue
          cover when there is no next issue; shared progress evaluator, batched
          card fetch (no per-cover fetch). */}
      <SeriesDetailHero
        threadId={thread.id}
        title={thread.title}
        status={thread.status}
        coverImageUrl={heroCoverImageUrl}
        comicVineIssueId={cardsByIssue.get(nextBoundaryIssueId ?? -1)?.comicvine_issue_id ?? null}
        lastRating={thread.last_rating ?? null}
        readCount={progress.status === 'known' ? progress.readCount : null}
        totalIssues={progress.status === 'known' ? progress.totalIssues : null}
        percentage={progress.status === 'known' ? progress.percentage : null}
        progressStatus={progress.status}
        nextIssueNumber={thread.next_unread_issue_number ?? null}
        issuesRemaining={thread.issues_remaining}
        onEdit={openEditModal}
      />

      <div className="px-2">
        <ReadingGraphProblemCard />
      </div>

      <div className="space-y-4 md:space-y-6">
        <NextIssueAvailabilitySection
          thread={thread}
          boundaryQuery={boundaryQuery}
          legacyBlockingInfo={legacyBlockingInfo}
          cardsByIssue={cardsByIssue}
        />
        {showLegacyProgressPanel && (
          <div className="surface-panel p-3 md:p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Reading Progress</h2>
              <span className="text-sm font-black text-[var(--theme-warning)]">
                Unknown/inconsistent progress
              </span>
            </div>
            <p className="text-xs text-[var(--theme-warning)]">
              Counter values appear inconsistent ({thread.issues_remaining} of {thread.total_issues} issues remaining).
            </p>
          </div>
        )}

        {thread.notes && (
          <div className="surface-panel p-3 md:p-4 space-y-2">
            <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Notes</h2>
            <p className="text-sm text-[var(--theme-text-primary)] whitespace-pre-wrap">{thread.notes}</p>
          </div>
        )}

        {thread.total_issues !== null && (
          <PublishingRunToggle threadId={thread.id} complete={thread.publishing_run_complete ?? false} />
        )}

        <ThreadDependenciesPanel
          thread={thread}
          connectedThreads={connectedThreads}
          connectedPending={connectedPending}
          connectedError={connectedError}
          boundaryQuery={boundaryQuery}
        />


        <div className="surface-panel p-3 md:p-4 space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-sm font-bold text-[var(--theme-text-muted)]">
              Tags
            </span>
          </div>
          {/* Series tags stay visible here read-only; editing them enters the
              canonical Edit Series workflow (#8260). */}
          <TagChips
            data={seriesTags.data}
            isPending={seriesTags.isPending}
            isError={seriesTags.isError}
            label="Tags"
            onRetry={() => void seriesTags.refetch()}
          />
        </div>

        {deepLinkNotice && (
          <p role="status" className="text-sm text-[var(--theme-text-muted)]">
            {deepLinkNotice}
          </p>
        )}

        {isMigrated && (
          <ThreadIssuesPanel
            thread={thread}
            issues={issues}
            issuesQuery={issuesQuery}
            issuesLoaded={issuesLoaded}
            issuesTotal={issuesTotal}
            issuesExpanded={issuesExpanded}
            issuesLoading={issuesLoading}
            issuesError={issuesError}
            nextPageToken={nextPageToken}
            bulkNotice={bulkNotice}
            setBulkNotice={setBulkNotice}
            bulkSelectMode={bulkSelectMode}
            selectedIssueIds={selectedIssueIds}
            setSelectedIssueIds={setSelectedIssueIds}
            rowTagsByIssueId={rowTagsByIssueId}
            deepLinkedIssueId={deepLinkedIssueId}
            setDeepLinkedIssueId={setDeepLinkedIssueId}
            handleToggleIssueSelection={handleToggleIssueSelection}
            issueCreatorsByIssueId={issueCreatorsByIssueId}
            seriesCreatorCredits={seriesCreatorCredits}
            setTagEditorIssue={setTagEditorIssue}
            cardsByIssue={cardsByIssue}
            handleToggleBulkSelect={handleToggleBulkSelect}
            handleToggleIssues={handleToggleIssues}
            handleLoadMore={handleLoadMore}
          />
        )}

        {!isMigrated && (
          <div className="surface-panel p-3 md:p-4 space-y-2">
            <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Issues Remaining</h2>
            <p className="text-sm text-[var(--theme-text-primary)]">{thread.issues_remaining} issues</p>
          </div>
        )}

        {thread.status === 'active' && (
          <div className="surface-panel p-3 md:p-4 space-y-2">
            <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Position in My Comics</h2>
            <p className="text-sm text-[var(--theme-text-primary)]">Position #{thread.queue_position}</p>
          </div>
        )}

        <div className="surface-panel p-3 md:p-4 space-y-2">
          <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Status</h2>
          <p className="text-sm font-black uppercase">{thread.status}</p>
        </div>
      </div>

      <ThreadEditModal
        thread={thread}
        client={client}
        isEditOpen={isEditOpen}
        editForm={editForm}
        setEditForm={setEditForm}
        editError={editError}
        editNotesId={editNotesId}
        issueToggleListRef={issueToggleListRef}
        updateMutation={updateMutation}
        handleEditClose={handleEditClose}
        handleEditSubmit={handleEditSubmit}
        setIsDependencyOpen={setIsDependencyOpen}
        setHasPendingIssueEdits={setHasPendingIssueEdits}
        openSeriesTagsOnOpen={threadTagEditorRequested}
      />

      <DiscardEditsModal
        showDiscardPrompt={showDiscardPrompt}
        setShowDiscardPrompt={setShowDiscardPrompt}
        setIsEditOpen={setIsEditOpen}
      />

      <DependencyBuilder
        thread={thread}
        isOpen={isDependencyOpen}
        onClose={() => setIsDependencyOpen(false)}
        onChanged={() => {
          if (thread) {
            void invalidateAfterDependencyChange(client, thread.id)
          }
        }}
      />

      {tagEditorIssue && (
        <TagEditor
          targetType="Issue"
          targetId={tagEditorIssue.id}
          targetLabel={`#${tagEditorIssue.issue_number}`}
          isOpen={tagEditorIssue !== null}
          onClose={() => setTagEditorIssue(null)}
        />
      )}
    </div>
  )
}
