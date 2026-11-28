import { useCallback, useRef, useState } from 'react'
import { useConnectedThreads, useReadingOrdersForThread } from '../../hooks/useReaderContext'
import { getApiErrorDetail } from '../../utils/apiError'
import type { RatePayload, Thread } from '../../types'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { queryClient } from '../../query/queryClient'
import { queryKeys } from '../../query/queryKeys'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { RatingThread, ThreadMetadata } from './types'
import type { PostRateReference } from './components/PostRateCopyPrompt'
import type { RateMutationOutcome } from '../../hooks/useRate'
import { RATING_THRESHOLD, buildRatingThread, createExplosion } from './utils'

interface UseRollRatingParams {
  state: RollPageState & RollPageStateSetters
  bootstrap?: RollBootstrapResponse | null
  rateMutation: { mutate: (payload: RatePayload) => Promise<RateMutationOutcome>; isPending: boolean }
  dismissPendingMutation: { mutate: () => Promise<void>; isPending: boolean }
  refetchBootstrap: () => Promise<RollBootstrapResponse | undefined>
  /** Direct issue command used only by manual Read Now saves (#6030). */
  saveManualDirectRead?: (rating: number) => Promise<void>
  /**
   * Reports that a committed cancel could not refresh Roll state. The rating
   * view has closed by then, so the page owns the visible recovery.
   */
  onRefreshFailed?: (refreshError: unknown) => void
}

/**
 * Owns the retained rating feature: entering the rating view from a roll,
 * pending read, stale read, or migration, plus submission, refresh, and
 * predicted-die feedback. Reading-order and connected-thread metadata live
 * here so the page never refetches them outside an explicit rating entry.
 */
export function useRollRating({
  state,
  bootstrap,
  rateMutation,
  dismissPendingMutation,
  refetchBootstrap,
  saveManualDirectRead,
  onRefreshFailed,
}: UseRollRatingParams) {
  const {
    activeRatingThread,
    manualDirectRead,
    threadToMigrate,
    suppressPendingAutoOpenRef,
    rating,
    setActiveRatingThread,
    setManualDirectRead,
    setErrorMessage,
    setIsActionSheetOpen,
    setIsDieModalOpen,
    setIsOverrideOpen,
    setIsRatingView,
    setIsRolling,
    setRating,
    setRolledResult,
    setSelectedThreadId,
    setShowMigrationDialog,
    setShowSimpleMigration,
    setThreadToMigrate,
  } = state

  const [lastRated, setLastRated] = useState<PostRateReference | null>(null)
  const [readingContextRequested, setReadingContextRequested] = useState(false)
  const [readingBoundariesRequested, setReadingBoundariesRequested] = useState(false)
  // A native button disables after the first click re-renders, but two taps in
  // the same tick would otherwise issue two direct issue writes. The idempotency
  // key protects the server; this guard protects the UI from a second intent.
  const manualSaveGuardRef = useRef(false)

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
      keepPendingSuppressed = false,
    ) => {
      const ratingThread = buildRatingThread(threadId, result, threadMetadata, bootstrap?.active_thread)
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
      // Manual sessions keep an unrelated pending offer suppressed so it
      // cannot replace the exact issue on screen (#6030).
      suppressPendingAutoOpenRef.current = keepPendingSuppressed
    },
    [
      bootstrap,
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
      refetchBootstrap()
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
    [refetchBootstrap, enterRatingView, setShowMigrationDialog, setThreadToMigrate, threadToMigrate],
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
      // The Rate mutation already fetches and publishes authoritative Roll
      // state, so this handler consumes that snapshot instead of issuing a
      // second bootstrap request.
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

    // Manual Read Now uses the exact issue's direct command. It never calls the
    // roll rate mutation, dismisses an offer, steps the die or moves the queue.
    if (manualDirectRead) {
      if (manualSaveGuardRef.current) return
      manualSaveGuardRef.current = true
      try {
        if (!saveManualDirectRead) throw new Error('Manual Read Now is unavailable.')
        await saveManualDirectRead(rating)
        setIsRatingView(false)
        setSelectedThreadId(null)
        setActiveRatingThread(null)
        setManualDirectRead(null)
        setErrorMessage('')
        // An unrelated pending offer stays server-side; it must not rehydrate
        // over the issue the reader just finished (#6030).
        suppressPendingAutoOpenRef.current = true
      } catch (error: unknown) {
        setErrorMessage(getApiErrorDetail(error))
      } finally {
        manualSaveGuardRef.current = false
      }
      return
    }

    if (rating >= RATING_THRESHOLD) createExplosion()

    suppressPendingAutoOpenRef.current = true

    const freshTotalIssues =
      bootstrap?.active_thread?.id === activeRatingThread?.id
        ? bootstrap?.active_thread?.total_issues ?? activeRatingThread?.total_issues
        : activeRatingThread?.total_issues

    if (activeRatingThread && freshTotalIssues === null) {
      setShowSimpleMigration(true)
      return
    }

    if (!activeRatingThread) return

    // The Rate mutation publishes authoritative Roll state for every successful
    // rating, so the next roll comes from that snapshot rather than a page-level
    // bootstrap refetch.

    try {
      const issueId = activeRatingThread.issue_id ?? activeRatingThread.next_issue_id
      if (issueId == null) {
        setErrorMessage('Unable to determine issue ID for rating')
        return
      }
      const outcome = await rateMutation.mutate({
        thread_id: activeRatingThread.id,
        rating,
        issue_id: issueId,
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
      // so the post-rate copy prompt can offer the clipboard string on the die view.
      setLastRated({
        title: activeRatingThread.title,
        issueNumber:
          activeRatingThread.next_issue_number ?? activeRatingThread.issue_number ?? '',
        rating,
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
    try {
      // Prefer the bootstrap cache after mapping/cache-effect invalidations have
      // already refreshed active roll observers, so this apply path does not
      // issue a duplicate network fetch (#5264). Correction saves that mutate
      // server state outside those helpers must force a fresh bootstrap read.
      const forceRefresh = options?.forceRefresh === true
      const cached = forceRefresh
        ? undefined
        : queryClient.getQueryData<RollBootstrapResponse>(queryKeys.roll.bootstrap())
      const latest = cached ?? (await refetchBootstrap())
      const refreshedThread = latest?.active_thread

      if (activeRatingThread && refreshedThread?.id === activeRatingThread.id) {
        setActiveRatingThread({
          ...activeRatingThread,
          issues_remaining: refreshedThread.issues_remaining ?? 0,
          queue_position: refreshedThread.queue_position ?? activeRatingThread.queue_position,
          total_issues: refreshedThread.total_issues ?? null,
          reading_progress: refreshedThread.reading_progress ?? null,
          issue_id: refreshedThread.issue_id ?? null,
          issue_number: refreshedThread.issue_number ?? null,
          issue_number_alias: refreshedThread.issue_number_alias ?? null,
          provider_issue_number: refreshedThread.provider_issue_number ?? null,
          next_issue_id: refreshedThread.next_issue_id ?? null,
          next_issue_number: refreshedThread.next_issue_number ?? null,
          last_rolled_result:
            refreshedThread.last_rolled_result ?? activeRatingThread.last_rolled_result,
        })
      }
    } catch (error: unknown) {
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  /**
   * Leaves the rating view without rating, discarding the in-flight pending read.
   *
   * Clearing local state alone is not enough: `useRollPendingSession` rehydrates
   * the rating view from `bootstrap.pending_thread_id` whenever one exists, so a
   * purely local exit is undone on the next render. Dismissing the pending read
   * and refetching is what makes the exit stick. This is also the single exit
   * path for the header's `Back to queue` chrome (issue #2712), so the header
   * action and the decision card's cancel cannot drift into different semantics.
   */
  const handleCancelRating = useCallback(
    async () => {
      // Manual entry has no pending offer to dismiss: a cancel must be a pure
      // local exit so an unrelated offer, die and queue stay exactly as they
      // were (#6030).
      if (manualDirectRead) {
        setIsRatingView(false)
        setSelectedThreadId(null)
        setActiveRatingThread(null)
        setManualDirectRead(null)
        setErrorMessage('')
        suppressPendingAutoOpenRef.current = true
        return
      }

      try {
        await dismissPendingMutation.mutate()
      } catch (error) {
        setErrorMessage(getApiErrorDetail(error))
        return
      }
      // The dismissal is committed: leave the rating view even when the
      // follow-up refresh fails, and say the refresh failed instead of
      // presenting a committed cancel as a failed one (#6029).
      const refreshError = await refetchBootstrap().then(
        () => null,
        (error: unknown) => error ?? new Error('Roll did not refresh'),
      )
      setIsRatingView(false)
      setRolledResult(null)
      setSelectedThreadId(null)
      setActiveRatingThread(null)
      setErrorMessage('')
      if (refreshError != null) {
        if (onRefreshFailed) onRefreshFailed(refreshError)
        else setErrorMessage(`Roll cancelled, but the page did not refresh. ${getApiErrorDetail(refreshError)}`)
      }
    },
    [
      dismissPendingMutation,
      manualDirectRead,
      refetchBootstrap,
      suppressPendingAutoOpenRef,
      onRefreshFailed,
      setManualDirectRead,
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
