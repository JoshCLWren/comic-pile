import { useCallback, useState } from 'react'
import { useConnectedThreads, useReadingOrdersForThread } from '../../hooks/useReaderContext'
import { getApiErrorDetail } from '../../utils/apiError'
import type { RatePayload, Thread } from '../../types'
import { invalidateRollResources } from '../../query/cacheEffects'
import { queryClient } from '../../query/queryClient'
import { issueCardsApi } from '../../services/issueCardsApi'
import {
  clearRollPendingSelection,
  useOptionalAuthUserId,
} from '../../state/rollPendingSelection'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { RatingThread, ThreadMetadata } from './types'
import type { PostRateReference } from './components/PostRateCopyPrompt'
import type { RateMutationOutcome } from '../../hooks/useRate'
import { RATING_THRESHOLD, buildRatingThread, createExplosion } from './utils'

interface UseRollRatingParams {
  state: RollPageState & RollPageStateSetters
  rateMutation: { mutate: (payload: RatePayload) => Promise<RateMutationOutcome>; isPending: boolean }
  /**
   * Exact card-projection cover URL already loaded for the rating view. It is
   * retained in the post-rate notice instead of being fetched again (#6111).
   */
  coverUrl?: string | null
  /** Canonical issue id paired with `coverUrl` for shared-cache publication. */
  issueId?: number | null
}

/**
 * Owns the retained rating feature: entering the rating view from a roll,
 * pending read, stale read, or migration, plus submission, refresh, and
 * predicted-die feedback. Reading-order and connected-thread metadata live
 * here so the page never refetches them outside an explicit rating entry.
 */
export function useRollRating({
  state,
  rateMutation,
  coverUrl,
  issueId,
}: UseRollRatingParams) {
  const {
    activeRatingThread,
    threadToMigrate,
    suppressPendingAutoOpenRef,
    rating,
    setActiveRatingThread,
    setErrorMessage,
    setIsActionSheetOpen,
    setIsDieModalOpen,
    setIsOverrideOpen,
    setIsRatingView,
    setIsRolling,
    setRating,
    setRolledResult,
    selectedThreadId,
    setSelectedThreadId,
    setShowMigrationDialog,
    setShowSimpleMigration,
    setThreadToMigrate,
  } = state

  const userId = useOptionalAuthUserId()

  const [lastRated, setLastRated] = useState<PostRateReference | null>(null)
  const [readingContextRequested, setReadingContextRequested] = useState(false)
  const [readingBoundariesRequested, setReadingBoundariesRequested] = useState(false)

  const readerContextRequested = readingContextRequested

  // Reading orders and connected-thread metadata belong to the Reading Context
  // surface only, so they stay disabled until that surface is requested. The
  // Reading Boundaries surface uses its own canonical explanation query, not
  // the recorded-association reader-context payload.
  //
  // React Query reports a disabled query as pending, so the loading flags are
  // gated on the request scope. Otherwise a card would render a permanent
  // spinner for a request the user never made.
  const {
    readingOrders,
    isPending: readingOrdersPending,
    isError: readingOrdersIsError,
    error: readingOrdersError,
  } = useReadingOrdersForThread(activeRatingThread?.id ?? null, readingContextRequested)

  const {
    connectedThreads,
    isPending: connectedThreadsPending,
    isError: connectedThreadsIsError,
    error: connectedThreadsError,
  } = useConnectedThreads(activeRatingThread?.id ?? null, readingContextRequested)

  const readingOrdersIsLoading = readingContextRequested && readingOrdersPending
  const connectedThreadsIsLoading = readingContextRequested && connectedThreadsPending

  const clearLastRated = useCallback(() => setLastRated(null), [])

  const fetchReadingContext = useCallback((_threadId: number | null) => {
    setReadingContextRequested(true)
  }, [])

  const fetchReadingBoundaries = useCallback(() => {
    setReadingBoundariesRequested(true)
  }, [])

  const enterRatingView = useCallback(
    async (
      threadId: number | null,
      result: number | null = null,
      threadMetadata: ThreadMetadata | null = null,
    ) => {
      const ratingThread = buildRatingThread(threadId, result, threadMetadata)
      if (!ratingThread) {
        setErrorMessage('Unable to load the selected thread.')
        setIsRatingView(false)
        return
      }

      setIsActionSheetOpen(false)
      setIsOverrideOpen(false)
      setIsDieModalOpen(false)

      // Starting a new rating session retires the previous post-rate copy prompt.
      setLastRated(null)
      setSelectedThreadId(threadId)
      if (result !== null) setRolledResult(result)
      setActiveRatingThread(ratingThread)

      // A fresh rating session starts with no reading details: reader context,
      // reading orders, and connected threads are user-triggered and never
      // carried over (or re-fetched) from a previous thread. Both optional
      // request scopes reset together so one issue can never leak an opened
      // surface into the next.
      setReadingContextRequested(false)
      setReadingBoundariesRequested(false)

      setRating(3.0)
      setErrorMessage('')
      setIsRatingView(true)
      suppressPendingAutoOpenRef.current = false
    },
    [
      suppressPendingAutoOpenRef,
      setSelectedThreadId,
      setRolledResult,
      setActiveRatingThread,
      setRating,
      setErrorMessage,
      setIsRatingView,
      setIsActionSheetOpen,
      setIsOverrideOpen,
      setIsDieModalOpen,
    ],
  )

  const handleMigrationComplete = useCallback(
    (migratedThread: Thread) => {
      void invalidateRollResources(queryClient)
      setShowMigrationDialog(false)
      setThreadToMigrate(null)
      // Migration materializes this series' issues; it does not change which
      // issue Roll offered. Carry the offer's identity forward, falling back to
      // the migrated thread's own frontier, so the rating that follows still
      // rates the exact issue the reader was offered.
      const retained = threadToMigrate
      enterRatingView(migratedThread.id, null, {
        ...migratedThread,
        issue_id: retained?.issue_id ?? migratedThread.next_unread_issue_id ?? null,
        issue_number: retained?.issue_number ?? migratedThread.next_unread_issue_number ?? null,
        next_issue_id: retained?.next_issue_id ?? migratedThread.next_unread_issue_id ?? null,
        next_issue_number: retained?.next_issue_number ?? migratedThread.next_unread_issue_number ?? null,
      })
    },
    [enterRatingView, setShowMigrationDialog, setThreadToMigrate, threadToMigrate],
  )

  const handleMigrationSkip = useCallback(() => {
    setShowMigrationDialog(false)
    if (threadToMigrate) enterRatingView(threadToMigrate.id, null, threadToMigrate)
  }, [enterRatingView, setShowMigrationDialog, threadToMigrate])

  const handleMigrationClose = useCallback(() => {
    setShowMigrationDialog(false)
    setThreadToMigrate(null)
  }, [setShowMigrationDialog, setThreadToMigrate])

  const handleSimpleMigrationComplete = useCallback(
    (issueNumber: string) => {
      // The Rate mutation already refreshes the scoped Roll resources, so
      // this handler consumes that outcome instead of issuing a second read.
      setShowSimpleMigration(false)
      const issueId = activeRatingThread!.issue_id ?? activeRatingThread!.next_issue_id
      if (issueId == null) {
        setErrorMessage('Unable to determine issue ID for rating')
        return
      }
      rateMutation
        .mutate({
          thread_id: activeRatingThread!.id,
          rating,
          issue_id: issueId,
          source: 'roll_offer',
        })
        .then((outcome) => {
          const rateResponse = outcome.rate
          if (rateResponse && activeRatingThread) {
            setActiveRatingThread({
              ...activeRatingThread,
              issues_remaining: rateResponse.issues_remaining,
              total_issues: rateResponse.total_issues ?? null,
              reading_progress: rateResponse.reading_progress ?? null,
              last_rolled_result: null,
            })
          }
          setLastRated({
            title: activeRatingThread!.title,
            issueNumber,
            rating,
            coverUrl,
            issueId,
            threadId: activeRatingThread!.id,
          })
          suppressPendingAutoOpenRef.current = true
          setIsRolling(false)
          setIsRatingView(false)
          setRolledResult(null)
          setSelectedThreadId(null)
          setActiveRatingThread(null)
          setErrorMessage('')
        })
        .catch((error: unknown) => {
          setErrorMessage(getApiErrorDetail(error))
        })
    },
    [
      activeRatingThread,
      rating,
      coverUrl,
      rateMutation,
      setShowSimpleMigration,
      suppressPendingAutoOpenRef,
      setIsRolling,
      setIsRatingView,
      setRolledResult,
      setSelectedThreadId,
      setActiveRatingThread,
      setErrorMessage,
    ],
  )

  function updateRatingUI(val: string) {
    const num = parseFloat(val)
    if (num === RATING_THRESHOLD) navigator.vibrate?.(8)
    setRating(num)
  }

  // The retired `POST /v1/rate/` route could also end the reading session from
  // the rating request. The native issue writer owns neither session lifecycle
  // nor that flag, and no caller requests it, so the parameter stays to keep
  // the rating-view contract intact without pretending the rating can finish a
  // session.
  async function handleSubmitRating(_finishSession = false) {
    navigator.vibrate?.(20)
    if (rating >= RATING_THRESHOLD) createExplosion()

    suppressPendingAutoOpenRef.current = true

    const freshTotalIssues = activeRatingThread?.total_issues

    if (activeRatingThread && freshTotalIssues === null) {
      setShowSimpleMigration(true)
      return
    }

    if (!activeRatingThread) return

    // The Rate mutation publishes authoritative Roll state for every successful
    // rating, so the next roll comes from that snapshot rather than a page-level
    // bootstrap refetch.

    try {
      const ratedIssueId = activeRatingThread.issue_id ?? activeRatingThread.next_issue_id
      if (ratedIssueId == null) {
        setErrorMessage('Unable to determine issue ID for rating')
        return
      }
      const outcome = await rateMutation.mutate({
        thread_id: activeRatingThread.id,
        rating,
        issue_id: ratedIssueId,
        source: 'roll_offer',
      })
      const rateResponse = outcome.rate

      if (rateResponse) {
        setActiveRatingThread({
          ...activeRatingThread,
          issues_remaining: rateResponse.issues_remaining,
          queue_position: rateResponse.queue_position,
          total_issues: rateResponse.total_issues ?? null,
          reading_progress: rateResponse.reading_progress ?? null,
          issue_id: rateResponse.next_unread_issue_id ?? null,
          issue_number: rateResponse.next_unread_issue_number ?? null,
          last_rolled_result: null,
        })
      }

      // Capture the just-rated comic reference before the thread state is cleared
      // so the post-rate notice can offer the clipboard string and the exact
      // cover URL the rating card already loaded (#6111).
      setLastRated({
        title: activeRatingThread.title,
        issueNumber:
          activeRatingThread.next_issue_number ?? activeRatingThread.issue_number ?? '',
        rating,
        coverUrl,
        issueId,
        threadId: activeRatingThread.id,
      })
      setIsRolling(false)
      setIsRatingView(false)
      setRolledResult(null)
      setSelectedThreadId(null)
      setActiveRatingThread(null)
      setErrorMessage('')
    } catch (error: unknown) {
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  async function handleRefreshThread(options?: { forceRefresh?: boolean }) {
    void options
    try {
      // Correction saves refresh the rating thread from one bounded scoped
      // card read for the exact active issue (#6497); no aggregate read.
      const activeIssueId = activeRatingThread?.issue_id ?? activeRatingThread?.next_issue_id
      if (!activeRatingThread || activeIssueId == null) return
      const [card] = await issueCardsApi.fetchCards([activeIssueId])
      if (!card) return
      setActiveRatingThread({
        ...activeRatingThread,
        title: card.thread_title ?? activeRatingThread.title,
        issue_id: card.issue_id ?? activeRatingThread.issue_id,
        issue_number: card.display_issue_number ?? card.issue_number ?? activeRatingThread.issue_number,
        issue_number_alias: card.issue_number_alias ?? activeRatingThread.issue_number_alias ?? null,
        provider_issue_number: card.provider_issue_number ?? activeRatingThread.provider_issue_number ?? null,
      })
    } catch (error: unknown) {
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  /**
   * Leaves the rating view without rating, discarding the in-flight pending
   * read (#6493). The pending selection is browser-owned, so cancelling is a
   * local clear only: no network request, and `useRollPendingSession` cannot
   * rehydrate a selection that no longer exists. This is also the single
   * exit path for the header's `Back to queue` chrome (issue #2712).
   */
  const handleCancelRating = useCallback(
    async () => {
      clearRollPendingSelection(userId, {
        threadId: activeRatingThread?.id ?? selectedThreadId,
        issueId: activeRatingThread?.issue_id ?? activeRatingThread?.next_issue_id ?? null,
      })
      suppressPendingAutoOpenRef.current = true
      setIsRatingView(false)
      setRolledResult(null)
      setSelectedThreadId(null)
      setActiveRatingThread(null)
      setErrorMessage('')
    },
    [
      userId,
      activeRatingThread,
      selectedThreadId,
      suppressPendingAutoOpenRef,
      setIsRatingView,
      setRolledResult,
      setSelectedThreadId,
      setActiveRatingThread,
      setErrorMessage,
    ],
  )

  return {
    readingOrders,
    connectedThreads,
    lastRated,
    clearLastRated,
    readingContextRequested,
    readingBoundariesRequested,
    readerContextRequested,
    fetchReadingContext,
    fetchReadingBoundaries,
    readingOrdersIsLoading,
    readingOrdersIsError,
    readingOrdersError,
    connectedThreadsIsLoading,
    connectedThreadsIsError,
    connectedThreadsError,
    enterRatingView,
    handleMigrationComplete,
    handleMigrationSkip,
    handleMigrationClose,
    handleSimpleMigrationComplete,
    updateRatingUI,
    handleSubmitRating,
    handleRefreshThread,
    handleCancelRating,
  }
}
