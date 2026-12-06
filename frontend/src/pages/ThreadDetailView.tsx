import { EligibilityExplanation } from '../components/EligibilityExplanation'
import { ReadingGraphProblemCard } from '../components/ReadingGraphProblemCard'
import { useThreadBlockingInfo } from '../hooks/useDependencies'
import { useReadingBoundaries } from '../hooks/useReadingBoundaries'
import { ReadingBoundaryExplanation } from '../components/ReadingBoundaryExplanation'
import { RecoveryActionLinks } from '../components/RecoveryActionLinks'
import { readingRecoveryLinks } from '../utils/recoveryActions'
import { useEffect, useId, useMemo, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom'
import Modal from '../components/Modal'
import LoadingSpinner from '../components/LoadingSpinner'
import { CrossoverTags } from '../components/CrossoverTags'
import { useCrossoverGroups } from '../hooks/useCrossoverGroups'
import { useThread, useUpdateThread } from '../hooks/useThread'
import { useConnectedThreads } from '../hooks/useReaderContext'
import { useThreadIssuePages } from '../hooks/useThreadIssues'
import { useThreadIssueCreators } from '../hooks/useThreadIssueCreators'
import { useThreadIssuesEffectiveTags } from '../hooks/useTags'
import {
  applyEditedThreadToQueuePages,
  invalidateAfterDependencyChange,
  invalidateAfterIssueEdit,
} from '../query/cacheEffects'
import { getApiErrorDetail } from '../utils/apiError'
import { evaluateReadingProgress } from '../utils/readingProgress'
import { parseRequestedIssueId } from '../utils/threadRoutes'
import type { ChangeEvent, FormEvent } from 'react'
import { getManualCreatorCreditList } from '../types'
import type { ManualCreatorCredit, Thread } from '../types'
import { getCreatorDisplayText } from '../utils/creatorUtils'
import { DEFAULT_CREATE_STATE, type EditThreadData, type QueueFormState } from '../pages/QueuePage/types'
import DependencyBuilder from '../components/DependencyBuilder'
import SeriesDetailHero from './SeriesDetailHero'
import { TagEditor } from '../components/Tags/TagEditor'
import { TagSection } from '../components/Tags/TagSection'
import { IssueTagRowChips } from '../components/Tags/IssueTagRowChips'
import { BulkTagToolbar } from '../components/Tags/BulkTagToolbar'
import { IssueToggleList, type IssueToggleListHandle } from '../pages/QueuePage/IssueToggleList'
import CompactIssueCardTrigger from '../components/CompactIssueCardTrigger'
import { indexIssueCards, useIssueCards } from '../hooks/useIssueCards'
import { CblComicFinder } from '../components/CblSourceFinder'
import { CreatorInput } from '../pages/QueuePage/QueueModals'
import {
  TAG_EDITOR_QUERY_PARAM,
  TAG_EDITOR_THREAD,
  tagEditorSearch,
} from '../components/Tags/sourceNavigation'

function IssueCreator({
  creators,
  fallbackCreators,
}: {
  creators: ManualCreatorCredit[]
  fallbackCreators: ManualCreatorCredit[]
}) {
  // Prefer the issue's own provider (ComicVine) creators so two issues in one
  // series can show different credits, even when the series carries manual
  // creator credits. The credits come from one bulk thread read
  // (`useThreadIssueCreators`), so expanding the issue list never fans out
  // into one provider-intelligence request per row; the series' manual
  // credits only fill issues without stored provider credits (#3461).
  const creatorsToShow = creators.length > 0 ? creators : fallbackCreators
  const displayText = getCreatorDisplayText(creatorsToShow)
  if (!displayText) return null
  return (
    <span className="text-xs text-[var(--theme-text-muted)]">
      by {displayText}
    </span>
  )
}

export default function ThreadDetailView() {
  const { id } = useParams<{ id: string }>()
  const location = useLocation()
  const navigate = useNavigate()
  const client = useQueryClient()
  const updateMutation = useUpdateThread()
  const activeThreadIdRef = useRef<number | null>(null)
  const editAutoOpenRef = useRef(false)
  const issueToggleListRef = useRef<IssueToggleListHandle>(null)

  // Normalize malformed ids (non-numeric, fractional, or non-positive) to null
  // so the view renders "Thread not found" instead of stalling on the loading
  // spinner: the thread/connected/issues hooks stay disabled with no error.
  const parsedThreadId = id ? Number(id) : NaN
  const threadId =
    Number.isInteger(parsedThreadId) && parsedThreadId > 0 ? parsedThreadId : null

  // Inherited-source links arrive as `/thread/<id>?tagEditor=thread` so a
  // source that points at this very page (for example a thread tag inherited
  // by one of its issues) still has a visible effect: it opens the thread's
  // own tag editor instead of re-entering the same page (issue #4332).
  const threadTagEditorRequested =
    new URLSearchParams(location.search).get(TAG_EDITOR_QUERY_PARAM) ===
    TAG_EDITOR_THREAD
  const setThreadTagEditorOpen = (open: boolean) => {
    navigate(
      {
        pathname: location.pathname || `/thread/${threadId ?? ''}`,
        search: tagEditorSearch(
          location.search,
          open ? TAG_EDITOR_THREAD : null,
        ),
        hash: location.hash,
      },
      { replace: true },
    )
  }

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
  const {
    connectedThreads,
    isPending: connectedPending,
    isError: connectedError,
  } = useConnectedThreads(threadId)
  // Key the crossover batch on the route-declared thread id, not the loaded
  // thread record. The id is already validated above, so the batch can run in
  // parallel with the thread-detail read instead of waiting behind a
  // waterfall (#4501).
  const {
    groupsByThreadId: crossoverGroupsByThreadId,
    isPending: crossoversPending,
    error: crossoversError,
  } = useCrossoverGroups(threadId != null ? [threadId] : [])

  const [isEditOpen, setIsEditOpen] = useState(false)
  const [editForm, setEditForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  const [editError, setEditError] = useState<string | null>(null)
  // MQA-QUEUE-008 / #4356: closing a dirty Edit Series draft via the dialog
  // close control (×, Escape, backdrop) asks whether to discard, mirroring the
  // queue page's Edit Series dialog. Queued deferred issue edits count as
  // unsaved changes until Save flushes them.
  const [showDiscardPrompt, setShowDiscardPrompt] = useState(false)
  const [hasPendingIssueEdits, setHasPendingIssueEdits] = useState(false)
  // Malformed `?issue=` values collapse to 0 (plain thread navigation) so a
  // stale or hand-edited link cannot drive pagination toward an impossible row.
  const requestedIssueId = parseRequestedIssueId(location.search)
  const requestedIssueRaw = new URLSearchParams(location.search).get('issue')
  const hasIssueParam = requestedIssueRaw !== null && requestedIssueRaw !== ''
  const focusedIssueRef = useRef<number | null>(null)
  const lastLocationKeyRef = useRef<string>(location.key)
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

  const issuesQuery = useThreadIssuePages(threadId, { enabled: issuesExpanded })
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
  const issueCardsQuery = useIssueCards(
    nextBoundaryIssueId == null ? visibleCardIds : [nextBoundaryIssueId, ...visibleCardIds],
    // The Next issue line renders the series title from these cards, so
    // they refresh on focus like the boundary query (#5486).
    { enabled: nextBoundaryIssueId != null || (issuesExpanded && !issuesError), refetchOnWindowFocus: 'always' },
  )
  const cardsByIssue = indexIssueCards(issueCardsQuery.data)

  useEffect(() => {
    if (activeThreadIdRef.current !== threadId) {
      activeThreadIdRef.current = threadId
      setIssuesExpanded(requestedIssueId > 0)
      focusedIssueRef.current = null
      lastLocationKeyRef.current = location.key
      setDeepLinkedIssueId(null)
      setDeepLinkNotice(null)
      setBulkSelectMode(false)
      setSelectedIssueIds(new Set())
      setBulkNotice(null)
      setTagEditorIssue(null)
    } else if (location.key !== lastLocationKeyRef.current) {
      // Back/Forward or other in-thread navigation: reset arrival state so the
      // new (or restored) target is re-applied deterministically.
      lastLocationKeyRef.current = location.key
      if (requestedIssueId > 0) {
        setIssuesExpanded(true)
      }
      focusedIssueRef.current = null
      setDeepLinkedIssueId(null)
      setDeepLinkNotice(null)
    } else if (requestedIssueId > 0 && focusedIssueRef.current !== requestedIssueId) {
      // Same thread, new issue target (e.g. a pasted link):
      // expand the list and clear any previous arrival state so the new target
      // is scrolled to, focused, and highlighted.
      setIssuesExpanded(true)
      focusedIssueRef.current = null
      setDeepLinkedIssueId(null)
      setDeepLinkNotice(null)
    } else if (requestedIssueId === 0) {
      // Plain thread navigation: clear arrival tracking without collapsing an
      // already-expanded list.
      focusedIssueRef.current = null
      setDeepLinkedIssueId(null)
      if (hasIssueParam) {
        setDeepLinkNotice("That issue isn't in this thread.")
      } else {
        setDeepLinkNotice(null)
      }
    }
  }, [threadId, requestedIssueId, location.key, hasIssueParam])

  // A rename in another tab must be reconciled as soon as this view regains
  // focus. TanStack Query v5's focus manager only listens for
  // `visibilitychange`, so regaining a still-visible window (a `focus` with no
  // visibility change) would otherwise wait out the 30s staleTime. Listen for
  // both events and refresh only the sources this view renders; when the
  // visibilitychange path already started a fetch, TanStack joins it instead
  // of issuing a duplicate request.
  const refetchBoundaries = boundaryQuery.refetch
  const refetchLegacyBlockingInfo = legacyBlockingInfo.refetch
  const refetchIssueCards = issueCardsQuery.refetch
  useEffect(() => {
    function onViewFocus() {
      if (document.visibilityState !== 'visible') return
      // `refetch()` still runs a disabled query's queryFn, so refresh only the
      // sources this view actually renders. Otherwise the canonical deployment
      // would POST a null thread id to the legacy blocking batch on every focus.
      if (threadId != null) {
        void refetch()
        void refetchBoundaries()
      }
      if (canonicalBoundaryUnavailable) void refetchLegacyBlockingInfo()
      if (nextBoundaryIssueId != null || (issuesExpanded && !issuesError)) void refetchIssueCards()
    }
    document.addEventListener('visibilitychange', onViewFocus)
    window.addEventListener('focus', onViewFocus)
    return () => {
      document.removeEventListener('visibilitychange', onViewFocus)
      window.removeEventListener('focus', onViewFocus)
    }
  }, [
    threadId,
    canonicalBoundaryUnavailable,
    nextBoundaryIssueId,
    issuesExpanded,
    issuesError,
    refetch,
    refetchBoundaries,
    refetchLegacyBlockingInfo,
    refetchIssueCards,
  ])

  // Deep-link arrival (#3626): jump straight to the exact canonical issue named
  // by `?issue=<issue_id>`, focus it so keyboard and assistive-technology users
  // start at the issue the link named, and mark it as the arrival target so it
  // is visually identifiable. Issue ids are canonical, so identically numbered
  // comics in other series cannot be targeted by mistake.
  useEffect(() => {
    // The thread tag editor can be opened by an inherited-source link while a
    // deep link names an issue row. The editor owns focus then; scrolling and
    // focusing the row behind the modal would steal focus out of the dialog
    // (issue #4332). Closing the editor restores the normal arrival behavior.
    if (threadTagEditorRequested) return
    if (!issuesExpanded || requestedIssueId <= 0) {
      setDeepLinkedIssueId(null)
      focusedIssueRef.current = null
      if (hasIssueParam && requestedIssueId === 0) {
        setDeepLinkNotice("That issue isn't in this thread.")
      }
      return
    }
    if (focusedIssueRef.current === requestedIssueId) return
    const row = document.getElementById(`issue-${requestedIssueId}`)
    if (!row) {
      if (issuesQuery.hasNextPage && !issuesQuery.isFetching && !issuesQuery.isFetchNextPageError) {
        void issuesQuery.fetchNextPage()
      } else if (!issuesQuery.hasNextPage || issuesQuery.isFetchNextPageError) {
        // Pagination exhausted or failed without finding the target; clear any
        // stale highlight from a previous navigation.
        setDeepLinkedIssueId(null)
        setDeepLinkNotice("That issue isn't in this thread.")
      }
      return
    }
    // `instant` skips smooth scrolling so a long issue list lands on the target
    // immediately; `preventScroll` stops the focus call from scrolling again.
    row.scrollIntoView?.({ block: 'center', behavior: 'instant' })
    row.focus({ preventScroll: true })
    focusedIssueRef.current = requestedIssueId
    setDeepLinkedIssueId(requestedIssueId)
    setDeepLinkNotice(null)
  }, [
    issuesExpanded,
    requestedIssueId,
    issuesQuery,
    hasIssueParam,
    location.key,
    threadTagEditorRequested,
  ])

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

  useEffect(() => {
    if (location.state?.openEditModal !== true || editAutoOpenRef.current || !thread) return
    editAutoOpenRef.current = true
    setEditForm({
      title: thread.title,
      issuesRemaining: thread.issues_remaining,
      notes: thread.notes || '',
      issues: '',
      lastIssueRead: 0,
      manualCreatorCredits: getManualCreatorCreditList(thread),
    })
    setIsEditOpen(true)
  }, [location.state, thread])

  function handleToggleIssues() {
    setIssuesExpanded((prev) => !prev)
  }

  function handleLoadMore() {
    if (thread && thread.total_issues !== null && nextPageToken) {
      void issuesQuery.fetchNextPage()
    }
  }

  const handleEditSubmit = async (event: FormEvent) => {
    event.preventDefault()
    const currentThread = thread!
    setEditError(null)

    try {
      // First, flush any pending issue mutations (add, delete, reorder)
      if (issueToggleListRef.current && issueToggleListRef.current.hasPendingMutations()) {
        await issueToggleListRef.current.flush()
      }

      const updateData: EditThreadData = {
        title: editForm.title,
        // Send the field verbatim so an emptied Notes field is sent as an
        // explicit clear. Only omitting `notes` leaves the saved value
        // unchanged (issue #3629).
        notes: editForm.notes,
        manual_creator_credits: editForm.manualCreatorCredits,
        // A stale snapshot must not overwrite a concurrent edit. The v2 PATCH
        // compares these values under the row lock and returns 409 on mismatch.
        expected: {
          title: currentThread.title,
          notes: currentThread.notes ?? null,
          manual_creator_credits: getManualCreatorCreditList(currentThread),
        },
      }

      if (currentThread.total_issues === null) {
        updateData.issues_remaining = Number(editForm.issuesRemaining)
      }

      const updatedThread = await updateMutation.mutate({
        id: currentThread.id,
        data: updateData,
      })

      applyEditedThreadToQueuePages(client, updatedThread)
      // Keep the editor mounted while its Undo affordance is live. Closing the
      // dialog here would unmount IssueToggleList and the undo bar with it,
      // leaving the reader no way to reverse the just-committed edit (#4654).
      if (!issueToggleListRef.current?.hasUndoPoint()) {
        setIsEditOpen(false)
      }

      if (updatedThread.total_issues !== null && issuesLoaded) {
        await issuesQuery.refetch()
      }
    } catch (error) {
      console.error('Failed to update thread or flush issues:', error)
      setEditError(`Failed to save series: ${getApiErrorDetail(error)}`)
    }
  }

  const openEditModal = () => {
    const currentThread = thread!

    setEditError(null)
    setEditForm({
      title: currentThread.title,
      issuesRemaining: currentThread.issues_remaining,
      notes: currentThread.notes || '',
      issues: '',
      lastIssueRead: 0,
      manualCreatorCredits: getManualCreatorCreditList(currentThread),
    })
    setIsEditOpen(true)
  }

  // Dirty check mirrors the queue page's Edit Series dialog (QueueModals):
  // any edited draft field or queued deferred issue edit must prompt before
  // the close control discards it.
  //
  // #5952: for a migrated thread (`total_issues !== null`) the issue count is
  // server-derived from the issue rows, not an editable draft field. A
  // completed toggle changes `thread.issues_remaining` on refetch while the
  // draft still holds the value captured when the dialog opened, so comparing
  // it would leave an already-saved, clean draft looking dirty. Only compare
  // the field when it is actually rendered (unmigrated threads); queued issue
  // edits are tracked separately by `hasPendingIssueEdits`.
  const initialCredits = thread ? getManualCreatorCreditList(thread) : []
  const editFormIsDirty =
    thread != null &&
    (editForm.title !== thread.title ||
      editForm.notes !== (thread.notes ?? '') ||
      (thread.total_issues === null && editForm.issuesRemaining !== thread.issues_remaining) ||
      JSON.stringify(editForm.manualCreatorCredits) !== JSON.stringify(initialCredits))
  const editHasUnsavedChanges = editFormIsDirty || hasPendingIssueEdits

  const handleEditClose = () => {
    if (editHasUnsavedChanges) {
      setShowDiscardPrompt(true)
      return
    }
    setIsEditOpen(false)
  }

  useEffect(() => {
    if (!isEditOpen) {
      setHasPendingIssueEdits(false)
      setShowDiscardPrompt(false)
      setEditError(null)
    }
  }, [isEditOpen])

  if (threadId === null || !thread) {
    if (threadId !== null && !thread && !threadError) {
      return <LoadingSpinner fullScreen />
    }

    return (
      <div className="space-y-6 md:space-y-8 pb-20">
        <header className="px-2">
          <h1 className="text-2xl md:text-4xl font-black tracking-tighter text-glow mb-1 uppercase">
            Thread Details
          </h1>
          <p className="text-base font-semibold text-[var(--theme-text-dim)]">
            View thread information
          </p>
        </header>
        <div className="text-center text-[var(--theme-text-dim)]">
          {threadError ? getApiErrorDetail(threadError) : 'Thread not found'}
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
  const crossoverGroups = crossoverGroupsByThreadId[thread.id] ?? []
  const seriesCreatorCredits = getManualCreatorCreditList(thread)
  const issueCreatorsByIssueId = issueCreatorsQuery.creatorsByIssueId

  return (
    <div className="space-y-6 md:space-y-8 pb-20">
      {/* Cover-led header (#6033): art from the batched next issue card, shared progress evaluator, no per-cover fetch. */}
      <SeriesDetailHero
        threadId={thread.id}
        title={thread.title}
        coverImageUrl={nextBoundaryIssueId != null ? (cardsByIssue.get(nextBoundaryIssueId)?.cover_image_url ?? null) : null}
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
        <section className="surface-panel rounded-xl p-3 md:p-4" aria-label="Next issue availability">
          <ReadingBoundaryExplanation
            explanation={boundaryQuery.data?.threads[thread.id]}
            isPending={boundaryQuery.isPending}
            isError={boundaryQuery.isError}
            cardsByIssue={cardsByIssue}
            onRetry={() => { void boundaryQuery.refetch() }}
            fallback={
              legacyBlockingInfo.isError ? (
                <div role="alert" className="text-sm text-[var(--theme-error)]">
                  <p>Unable to load reading requirements.</p>
                  <button type="button" className="min-h-11 underline" onClick={() => void legacyBlockingInfo.refetch()}>Retry requirements</button>
                </div>
              ) : legacyBlockingInfo.isPending ? (
                <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading reading requirements…</p>
              ) : (
                <EligibilityExplanation
                  isBlocked={legacyBlockingInfo.data?.threads[thread.id]?.is_blocked ?? thread.is_blocked}
                  reasons={legacyBlockingInfo.data?.threads[thread.id]?.blocking_reasons ?? thread.blocking_reasons}
                  dependencies={legacyBlockingInfo.data?.threads[thread.id]?.blocking_dependencies}
                  emptyLabel={thread.status === 'completed' ? 'Every issue is read' : thread.status !== 'active' ? 'Series is inactive' : thread.next_unread_issue_number ? `Next unread: #${thread.next_unread_issue_number}` : thread.total_issues == null && thread.issues_remaining > 0 ? 'Available now' : 'No available unread issue'}
                />
              )
            }
          />
          {(() => {
            const boundary = boundaryQuery.data?.threads[thread.id]
            if (!boundary || boundary.state !== 'blocked') return null
            const recoveryIssue = boundary.next?.issue ?? boundary.blockers
              ?.flatMap((blocker) => blocker.waiting_on ?? [])
              .find((issue) => Number.isInteger(issue.issue_id) && issue.issue_id > 0)
            if (!recoveryIssue || !Number.isInteger(recoveryIssue.issue_id) || recoveryIssue.issue_id <= 0) return null
            const card = cardsByIssue.get(recoveryIssue.issue_id)
            const links = readingRecoveryLinks({
              threadId: recoveryIssue.thread_id,
              issueId: recoveryIssue.issue_id,
              authoredIssueNumber: recoveryIssue.issue_number,
              mappingState: card?.mapping_state,
              hasConfirmedIdentity: card?.has_confirmed_identity,
              issueNumberAlias: card?.issue_number_alias,
              providerIssueNumber: card?.provider_issue_number,
              reasons: boundary.blockers?.map((blocker) => blocker.reason),
              blockers: boundary.blockers?.flatMap((blocker) =>
                (blocker.waiting_on ?? []).map((issue) => ({
                  label: blocker.reason,
                  threadId: issue.thread_id,
                  issueId: issue.issue_id,
                  listId: issue.reading_lists?.[0]?.list_id ?? null,
                })),
              ),
            })
            return <RecoveryActionLinks links={links} />
          })()}
        </section>
        {showLegacyProgressPanel && (
          <div className="surface-panel p-3 md:p-4 space-y-3">
            <div className="flex justify-between items-center">
              <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
                Reading Progress
              </span>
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
            <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
              Notes
            </span>
            <p className="text-sm text-[var(--theme-text-primary)] whitespace-pre-wrap">{thread.notes}</p>
          </div>
        )}

        <div className="surface-panel p-3 md:p-4 space-y-2">
          <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
            Dependencies
          </span>
          {connectedError && (
            <p className="text-xs text-[var(--theme-error)]" role="alert">Unable to load dependencies.</p>
          )}
          {!connectedError && connectedPending && (
            <p className="text-xs text-[var(--theme-text-dim)]">Loading dependencies...</p>
          )}
          {!connectedError && !connectedPending && connectedThreads.length === 0 && (
            <p className="text-xs text-[var(--theme-text-dim)]">No recorded series prerequisites</p>
          )}
          {!connectedError && !connectedPending && connectedThreads.length > 0 && (
            <div className="space-y-3">
              {(() => {
                // A circular connection shares a real dependency loop with
                // this series (#3239, #3596). Listing it under "Blocked by"
                // and "Blocking" simultaneously would present the impossible
                // reading order as if it were ordinary, so it is presented
                // once in its own region and excluded from both directional
                // lists.
                const circular = connectedThreads.filter((t) => t.is_circular)
                const oneWay = connectedThreads.filter((t) => !t.is_circular)
                const blockedBy = oneWay.filter((t) => t.connection_type.includes('blocked_by'))
                const blocking = oneWay.filter((t) => t.connection_type.includes('blocks'))

                return (
                  <>
                    {circular.length > 0 && (
                      <div className="space-y-1">
                        <h3 className="text-base font-bold text-[var(--theme-warning)]">⚠️ Circular Dependencies</h3>
                        <p className="text-xs text-[var(--theme-text-muted)]">
                          These recorded prerequisite relationships form a cycle. Current reading
                          eligibility is explained above; recorded associations alone are not
                          evidence that a comic is blocked.
                        </p>
                        {circular.map((t) => (
                          <Link
                            key={`circular-${t.thread_id}`}
                            to={`/thread/${t.thread_id}`}
                            className="flex items-center gap-2 p-2 rounded-lg border border-[var(--theme-warning)]/40 bg-[var(--theme-warning)]/10 hover:bg-[var(--theme-warning)]/20 transition-colors"
                            aria-label={`Open ${t.title} (circular dependency)`}
                          >
                            <span aria-hidden="true">⚠️</span>
                            <span className="text-sm text-[var(--theme-warning)] truncate">
                              {t.title}{t.issue_number ? `: #${t.issue_number}` : ''}
                            </span>
                          </Link>
                        ))}
                      </div>
                    )}

                    <div className="space-y-1">
                      <h3 className="text-base font-bold text-[var(--theme-text-muted)]">Recorded incoming prerequisites</h3>
                      {blockedBy.length === 0 && (() => {
                        const circularBlockers = circular.filter((t) => t.connection_type.includes('blocked_by'))
                        const readingBoundary = boundaryQuery.data?.threads[thread.id]
                        const blockedByReadingCycle =
                          readingBoundary?.state === 'blocked' &&
                          (readingBoundary.blockers ?? []).some((blocker) => blocker.kind === 'reading_cycle')
                        if (circularBlockers.length > 0 && blockedByReadingCycle) {
                          return (
                            <p className="text-xs text-[var(--theme-warning)]">
                              Blocked by the circular {circularBlockers.length === 1 ? 'dependency' : 'dependencies'} listed above.
                            </p>
                          )
                        }
                        return <p className="text-xs text-[var(--theme-text-dim)]">No recorded incoming prerequisites</p>
                      })()}
                      {blockedBy.map((t) => (
                        <Link
                          key={`${t.dependency_id}-blocked-by`}
                          to={`/thread/${t.thread_id}`}
                          className="flex items-center gap-2 p-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)] hover:bg-[var(--theme-bg-hover)] transition-colors"
                          aria-label={`Open ${t.title}`}
                        >
                          <span aria-hidden="true">🔒</span>
                          <span className="text-sm text-[var(--theme-text-primary)] truncate">
                            {t.title}{t.issue_number ? `: #${t.issue_number}` : ''}
                          </span>
                        </Link>
                      ))}
                    </div>
                    <div className="space-y-1">
                      <h3 className="text-base font-bold text-[var(--theme-text-muted)]">Recorded outgoing prerequisites</h3>
                      {blocking.length === 0 && <p className="text-xs text-[var(--theme-text-dim)]">No recorded outgoing prerequisites</p>}
                      {blocking.map((t) => (
                        <Link
                          key={`${t.dependency_id}-blocking`}
                          to={`/thread/${t.thread_id}`}
                          className="flex items-center gap-2 p-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)] hover:bg-[var(--theme-bg-hover)] transition-colors"
                          aria-label={`Open ${t.title}`}
                        >
                          <span aria-hidden="true">🔓</span>
                          <span className="text-sm text-[var(--theme-text-primary)] truncate">
                            {t.title}{t.issue_number ? `: #${t.issue_number}` : ''}
                          </span>
                        </Link>
                      ))}
                    </div>
                  </>
                )
              })()}
            </div>
          )}
        </div>

        <div className="surface-panel p-3 md:p-4 space-y-2">
          <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
            Crossovers
          </span>
          {crossoversPending && <p className="text-xs text-[var(--theme-text-dim)]">Loading crossovers...</p>}
          {!crossoversPending && crossoversError && (
            <p className="text-xs text-[var(--theme-error)]">Unable to load crossover memberships.</p>
          )}
          {!crossoversPending && !crossoversError && crossoverGroups.length === 0 && (
            <p className="text-xs text-[var(--theme-text-dim)]">No crossover memberships</p>
          )}
          {!crossoversPending && !crossoversError && (
            <CrossoverTags groups={crossoverGroups} label={`${thread.title} crossovers`} />
          )}
        </div>

        <div className="surface-panel p-3 md:p-4 space-y-2">
          <TagSection
            targetType="Thread"
            targetId={thread.id}
            targetLabel={thread.title}
            editorOpen={threadTagEditorRequested}
            onEditorOpenChange={setThreadTagEditorOpen}
          />
        </div>

        {deepLinkNotice && (
          <p role="status" className="text-sm text-[var(--theme-text-muted)]">
            {deepLinkNotice}
          </p>
        )}

        {isMigrated && (
          <div className="surface-panel p-3 md:p-4 space-y-3">
            <div className="flex justify-between items-center gap-2">
              <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
                Issues ({issuesTotal > 0 ? issuesTotal : (thread.total_issues ?? issues.length)})
              </span>
              <div className="flex items-center gap-3">
                <button
                  type="button"
                  onClick={handleToggleBulkSelect}
                  aria-pressed={bulkSelectMode}
                  className="text-xs font-black uppercase tracking-widest text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)]"
                >
                  {bulkSelectMode ? 'Done' : 'Select'}
                </button>
                <button
                  type="button"
                  onClick={handleToggleIssues}
                  className="text-xs font-black uppercase tracking-widest text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)]"
                >
                  {issuesExpanded ? 'Collapse' : 'Expand'}
                </button>
              </div>
            </div>

            {!issuesExpanded && (
              <p className="text-xs text-[var(--theme-text-dim)]">
                {thread.next_unread_issue_number
                  ? `Next up: #${thread.next_unread_issue_number}`
                  : 'All issues read'}
              </p>
            )}

              {issuesExpanded && (
                <div className="space-y-2 mt-3">
                {bulkNotice && (
                  <p role="status" className="text-xs text-[var(--theme-text-muted)]">
                    {bulkNotice}
                  </p>
                )}
                {bulkSelectMode && (
                  <BulkTagToolbar
                    selectedIds={[...selectedIssueIds]}
                    onClearSelection={() => setSelectedIssueIds(new Set())}
                    onDone={(summary) => setBulkNotice(summary)}
                  />
                )}
                {issuesLoading && issues.length === 0 && (
                  <p className="text-xs text-[var(--theme-text-dim)]">Loading issues...</p>
                )}

                {issuesError && !issuesLoading && (
                  <div className="space-y-2">
                    <p className="text-xs text-[var(--theme-error)]">Failed to load issues</p>
                    <button
                      type="button"
                      onClick={() => {
                        void issuesQuery.refetch()
                      }}
                      className="text-xs font-black uppercase tracking-widest text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)]"
                    >
                      Retry
                    </button>
                  </div>
                )}

                {issuesLoaded && !issuesLoading && !issuesError && issues.length === 0 && (
                  <p className="text-xs text-[var(--theme-text-dim)]">No issues yet</p>
                )}

                {issuesLoaded && issues.length > 0 && (
                  <div className="space-y-2">
                    {issues.map((issue) => {
                      const rowTags = rowTagsByIssueId.get(issue.id)
                      return (
                        <div
                          key={issue.id}
                          id={`issue-${issue.id}`}
                          tabIndex={-1}
                          role="group"
                          aria-label={`Issue #${issue.issue_number} in ${thread.title}`}
                          onBlur={
                            deepLinkedIssueId === issue.id
                              ? () => setDeepLinkedIssueId(null)
                              : undefined
                          }
                          className={`space-y-1.5 p-2 rounded-lg border ${
                            issue.status === 'read'
                              ? 'bg-[var(--theme-success)]/10 border-[var(--theme-success)]/20'
                              : 'bg-[var(--theme-bg-hover)] border-[var(--theme-border)]'
                          }${deepLinkedIssueId === issue.id ? ' issue-deep-link-target' : ''}`}
                        >
                          <div className="flex items-center justify-between gap-3">
                            <span className="flex min-w-0 items-center gap-2">
                              {bulkSelectMode && (
                                <input
                                  type="checkbox"
                                  checked={selectedIssueIds.has(issue.id)}
                                  onChange={() => handleToggleIssueSelection(issue.id)}
                                  aria-label={`Select issue #${issue.issue_number}`}
                                  className="h-4 w-4 shrink-0 accent-[var(--theme-comic-accent)]"
                                />
                              )}
                              <span className="text-sm font-medium text-[var(--theme-text-primary)]">
                                #{issue.issue_number}
                              </span>
                              <IssueCreator
                                creators={issueCreatorsByIssueId.get(issue.id) ?? []}
                                fallbackCreators={seriesCreatorCredits}
                              />
                            </span>
                            <div className="flex items-center gap-3">
                              <CblComicFinder
                                issueId={issue.id}
                                comicLabel={`${thread.title} #${issue.issue_number}`}
                                backTo={`/thread/${thread.id}`}
                                backLabel="Series"
                                testIdPrefix={`cbl-comic-${issue.id}`}
                              />
                              <button
                                type="button"
                                onClick={() =>
                                  setTagEditorIssue({
                                    id: issue.id,
                                    issue_number: issue.issue_number,
                                  })
                                }
                                aria-label={`Edit tags for issue #${issue.issue_number}`}
                                title={`Edit tags for issue #${issue.issue_number}`}
                                className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)] hover:text-[var(--theme-comic-accent)]"
                              >
                                Tags
                              </button>
                              <span className="text-xs font-black uppercase tracking-widest">
                                {issue.status === 'read' ? (
                                  <span className="text-[var(--theme-success)]">Read</span>
                                ) : (
                                  <span className="text-[var(--theme-text-dim)]">Unread</span>
                                )}
                              </span>

                            </div>
                          </div>
                          {rowTags && (
                            <IssueTagRowChips
                              data={rowTags}
                              issueNumber={issue.issue_number}
                            />
                          )}
                          <CompactIssueCardTrigger
                            issueId={issue.id}
                            card={cardsByIssue.get(issue.id)}
                            threadTitle={thread.title}
                            issueNumber={issue.issue_number}
                            status={issue.status === 'read' ? 'read' : 'unread'}
                            onMutated={() => { void issuesQuery.refetch() }}
                          />
                        </div>
                      )
                    })}
                  </div>
                )}

                {nextPageToken && !issuesLoading && (
                  <button
                    type="button"
                    onClick={handleLoadMore}
                    className="w-full py-2 rounded-lg border border-[var(--theme-border)] text-xs font-black uppercase tracking-widest text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] hover:border-[var(--theme-border)]"
                  >
                    Load more
                  </button>
                )}

                {issuesLoading && issues.length > 0 && (
                  <p className="text-xs text-[var(--theme-text-dim)]">Loading more...</p>
                )}
              </div>
            )}
          </div>
        )}

        {!isMigrated && (
          <div className="surface-panel p-3 md:p-4 space-y-2">
            <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
              Issues Remaining
            </span>
            <p className="text-sm text-[var(--theme-text-primary)]">{thread.issues_remaining} issues</p>
          </div>
        )}

        {thread.status === 'active' && (
          <div className="surface-panel p-3 md:p-4 space-y-2">
            <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
              Queue Position
            </span>
            <p className="text-sm text-[var(--theme-text-primary)]">Position #{thread.queue_position}</p>
          </div>
        )}

        <div className="surface-panel p-3 md:p-4 space-y-2">
          <span className="text-xs font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
            Status
          </span>
          <p className="text-sm font-black uppercase">{thread.status}</p>
        </div>
      </div>

      <Modal
        isOpen={isEditOpen}
        title="Edit Series"
        onClose={handleEditClose}
        overlayClassName="edit-modal__overlay"
      >
        <div className="space-y-4">
          <form id="edit-thread-form" className="space-y-4" onSubmit={handleEditSubmit}>
            <div className="space-y-2">
              <label className="text-sm font-medium text-[var(--theme-text-dim)]">
                Title
              </label>
              <input
                value={editForm.title}
                onChange={(event) => setEditForm({ ...editForm, title: event.target.value })}
                className="w-full rounded-xl px-3 py-2 text-sm form-control"
                required
              />
            </div>

            {thread.total_issues === null && (
              <div className="space-y-2">
                <label className="text-sm font-medium text-[var(--theme-text-dim)]">
                  Issues Remaining
                </label>
                <input
                  type="number"
                  min="0"
                  value={editForm.issuesRemaining}
                  onChange={(event: ChangeEvent<HTMLInputElement>) =>
                    setEditForm({
                      ...editForm,
                      issuesRemaining: Number.parseInt(event.target.value, 10) || 0,
                    })
                  }
                  className="w-full rounded-xl px-3 py-2 text-sm form-control"
                />
              </div>
            )}

            <div className="space-y-2">
              <label htmlFor={editNotesId} className="text-sm font-medium text-[var(--theme-text-dim)]">
                Notes
              </label>
              <textarea
                id={editNotesId}
                value={editForm.notes}
                onChange={(event) => setEditForm({ ...editForm, notes: event.target.value })}
                className="w-full rounded-xl px-3 py-2 text-sm form-control min-h-[80px]"
              />
            </div>
            <CreatorInput
              creators={editForm.manualCreatorCredits}
              onChange={(next) => setEditForm({ ...editForm, manualCreatorCredits: next })}
            />
          </form>

          {thread.total_issues !== null && (
            <IssueToggleList
              ref={issueToggleListRef}
              threadId={thread.id}
              onOpenDependencies={() => setIsDependencyOpen(true)}
              onIssueChanged={() => {
                // Issue mutations can satisfy blockers or change Queue/Thread/Roll/Reading
                // List projections; reconcile all open views without a hard reload (#5537).
                void invalidateAfterIssueEdit(client, thread.id)
              }}
              deferred={true}
              onPendingMutationsChange={setHasPendingIssueEdits}
            />
          )}

          {editError && (
            <p
              role="alert"
              data-testid="thread-edit-error"
              className="rounded-xl border border-[var(--theme-danger)] bg-[var(--theme-bg-panel)] p-3 text-sm text-[var(--theme-danger)]"
            >
              {editError}
            </p>
          )}

          <button
            type="submit"
            form="edit-thread-form"
            disabled={updateMutation.isPending}
            className="w-full py-3 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60"
          >
            {updateMutation.isPending ? 'Saving...' : 'Save Changes'}
          </button>
        </div>
      </Modal>

      <Modal
        isOpen={showDiscardPrompt}
        title="Discard changes?"
        onClose={() => setShowDiscardPrompt(false)}
        data-testid="discard-edit-changes-dialog"
      >
        <div className="space-y-4">
          <p className="text-sm text-[var(--theme-text-muted)]">
            Your unsaved title, notes, creator, or issue changes will be discarded.
          </p>
          <div className="flex flex-col-reverse sm:flex-row gap-2 sm:justify-end">
            <button
              type="button"
              onClick={() => setShowDiscardPrompt(false)}
              className="min-h-11 sm:min-h-9 rounded-lg border border-[var(--theme-border)] px-4 py-2 text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors"
            >
              Keep editing
            </button>
            <button
              type="button"
              onClick={() => {
                setShowDiscardPrompt(false)
                setIsEditOpen(false)
              }}
              className="min-h-11 sm:min-h-9 rounded-lg bg-[var(--theme-danger)] px-4 py-2 text-xs font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-danger-hover)] transition-colors"
            >
              Discard changes
            </button>
          </div>
        </div>
      </Modal>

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
