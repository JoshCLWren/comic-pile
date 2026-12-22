import { useLikedThreshold } from '../../hooks/useLikedThreshold'
import { useCallback, useEffect, useRef, useState } from 'react'
import { useConnectedThreads, useReadingOrdersForThread } from '../../hooks/useReaderContext'
import { useIssueAffinity } from '../../hooks/useIssueAffinity'
import { getApiErrorDetail } from '../../utils/apiError'
import type { RatePayload, Thread } from '../../types'
import type { RollPoolThread } from '../../types/roll'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { RatingThread, ThreadMetadata } from './types'
import type { PostRateReference } from './components/PostRateCopyPrompt'
import type { RateMutationOutcome } from '../../hooks/useRate'
import { buildRatingThread, createExplosion } from './utils'
import { DEFAULT_ESTIMATE, predictedRating } from './ratingPrediction'

interface UseRollRatingParams {
  state: RollPageState & RollPageStateSetters
  rateMutation: { mutate: (payload: RatePayload) => Promise<RateMutationOutcome>; isPending: boolean }
  refetchRollPool: () => Promise<void>
  /**
   * Browser-owned pending selection (#6493). A successful rating of the exact
   * pending issue clears it; a failed rating keeps it; cancel clears it
   * locally with no server call.
   */
  pendingSelection?: RollPendingSelectionController | null
  /** Visible pool threads, used only to refresh identity fields in the rating view. */
  rollPool?: RollPoolThread[]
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
  refetchRollPool,
  pendingSelection,
  rollPool,
  coverUrl,
  issueId,
}: UseRollRatingParams) {
  // The liked line is only used while a rating is open, so the read starts with
  // the rating panel instead of on Roll's mount (#4276).
  const likedThreshold = useLikedThreshold({ enabled: state.activeRatingThread != null })
  const {
    activeRatingThread,
    threadToMigrate,
    suppressPendingAutoOpenRef,
    isRatingView,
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
    setSelectedThreadId,
    setShowMigrationDialog,
    setShowSimpleMigration,
    setThreadToMigrate,
  } = state

  const [lastRated, setLastRated] = useState<PostRateReference | null>(null)
  const [readingContextRequested, setReadingContextRequested] = useState(false)
  const [readingBoundariesRequested, setReadingBoundariesRequested] = useState(false)
  // A held Enter/Space repeats the button's click before React can re-render it
  // disabled, and an interrupted submission may resolve twice. The guard is
  // synchronous and releases only on a retryable failure (#6638).
  const submitGuardRef = useRef(false)
  // True once the reader moves the rating control themselves. A prediction
  // that resolves late may fill a pristine rating but must never overwrite a
  // value the reader already picked (#7751).
  const ratingPickedRef = useRef(false)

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

  const ratingIssueId =
    activeRatingThread?.issue_id ?? activeRatingThread?.next_issue_id ?? null
  // The prediction belongs to the rating area, so it reads only while that area
  // is open. A roll in flight keeps it idle: the prediction is heavy and must
  // never compete with the offer (#7491).
  const affinity = useIssueAffinity(isRatingView ? ratingIssueId : null, {
    rollPending: state.isRolling,
  })
  // Match the response to the issue that requested it: a suppressed duplicate
  // resolves to its canonical id, and a previous issue's late result must not
  // read as this one's prediction.
  const prediction = affinity.data?.requestedIssueId === ratingIssueId
    ? affinity.data.prediction
    : undefined
  const predictedRatingValue = predictedRating(prediction)
  const predictionIsPending = ratingIssueId != null && affinity.isPending
  const predictionIsError = ratingIssueId != null && affinity.isError

  // One rating session per offered issue. Re-entering (or hydrating a pending
  // read) resets the pristine flag so the new issue's prediction may fill it;
  // metadata refreshes of the same issue keep the reader's pick.
  const ratingTargetKey = activeRatingThread
    ? `${activeRatingThread.id}:${ratingIssueId ?? 'none'}`
    : null
  useEffect(() => {
    ratingPickedRef.current = false
  }, [ratingTargetKey])

  // Fill a pristine rating from the prediction. The reader's own pick always
  // wins, including one made while a slow prediction was still in flight
  // (#7751); a failed or missing prediction leaves the 3.5 floor in place.
  useEffect(() => {
    if (!isRatingView) return
    if (ratingPickedRef.current) return
    if (predictedRatingValue == null) return
    setRating(predictedRatingValue)
  }, [isRatingView, predictedRatingValue, setRating])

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
      const ratingThread = buildRatingThread(threadId, result, threadMetadata, null)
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

      // #7751 replaces #7506: a fresh rating starts at the prediction (applied
      // when it resolves) and never below the existing 3.5 floor, so Save is
      // usable without a pick while a late prediction still cannot overwrite one.
      ratingPickedRef.current = false
      setRating(DEFAULT_ESTIMATE)
      setErrorMessage('')
      submitGuardRef.current = false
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
      void refetchRollPool()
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
    [refetchRollPool, enterRatingView, setShowMigrationDialog, setThreadToMigrate, threadToMigrate],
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
    (issueNumber: string, offerIssueId?: number | null) => {
      // A null rating can still arrive from a stale control; the guard keeps
      // the migration completion from submitting a value that was never set.
      if (rating === null) return
      const pickedRating = rating
      // The Rate mutation already fetches and publishes authoritative Roll
      // state, so this handler consumes that snapshot instead of issuing a
      // second bootstrap request.
      setShowSimpleMigration(false)
      const issueId = offerIssueId !== undefined
        ? offerIssueId
        : activeRatingThread!.issue_id ?? activeRatingThread!.next_issue_id
      if (issueId == null) {
        setErrorMessage('Unable to determine issue ID for rating')
        return
      }
      rateMutation
        .mutate({
          thread_id: activeRatingThread!.id,
          rating: pickedRating,
          issue_id: issueId,
          source: 'roll_offer',
        })
        .then((outcome) => {
          // A successful rating of the exact pending issue clears the
          // browser selection (#6493); the catch below keeps it on failure.
          pendingSelection?.clearForIssue(issueId)
          const rateResponse = outcome.rate
          if (rateResponse && activeRatingThread) {
            setActiveRatingThread({
              ...activeRatingThread,
              issues_remaining: rateResponse.issues_remaining,
              total_issues: rateResponse.total_issues ?? null,
              reading_progress: rateResponse.reading_progress ?? null,
              last_rolled_result: null,
              last_rolled_die_size: null,
            })
          }
          setLastRated({
            title: activeRatingThread!.title,
            issueNumber,
            rating: pickedRating,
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
      pendingSelection,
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
    // The reader owns the value from the first interaction, even if it matches
    // the current prediction: a late prediction never replaces it (#7751).
    ratingPickedRef.current = true
    if (num === likedThreshold) navigator.vibrate?.(8)
    setRating(num)
  }

  // The retired `POST /v1/rate/` route could also end the reading session from
  // the rating request. The native issue writer owns neither session lifecycle
  // nor that flag, and no caller requests it, so the parameter stays to keep
  // the rating-view contract intact without pretending the rating can finish a
  // session.
  async function handleSubmitRating(_finishSession = false, offerIssueId?: number | null) {
    // A null rating can still arrive from a stale control; the submit path
    // itself refuses too, so no missing value can reach the mutation.
    if (rating === null) return
    const pickedRating = rating
    if (submitGuardRef.current) return
    submitGuardRef.current = true
    navigator.vibrate?.(20)
    if (pickedRating >= likedThreshold) createExplosion()

    suppressPendingAutoOpenRef.current = true

    // The offer snapshot carried in the rating thread is the total-issues
    // source; a null total still routes through simple migration (#6493
    // removed the Bootstrap active-thread fallback).
    const freshTotalIssues = activeRatingThread?.total_issues

    if (activeRatingThread && freshTotalIssues === null) {
      submitGuardRef.current = false
      setShowSimpleMigration(true)
      return
    }

    if (!activeRatingThread) {
      submitGuardRef.current = false
      return
    }

    // The Rate mutation publishes authoritative Roll state for every successful
    // rating, so the next roll comes from that snapshot rather than a page-level
    // bootstrap refetch.

    try {
      // The result screen passes the exact issue id of the offer it rendered
      // (#7519); never fall back to another issue or the current pending offer.
      const ratedIssueId = offerIssueId !== undefined
        ? offerIssueId
        : activeRatingThread.issue_id ?? activeRatingThread.next_issue_id
      if (ratedIssueId == null) {
        submitGuardRef.current = false
        setErrorMessage('Unable to determine issue ID for rating')
        return
      }
      const outcome = await rateMutation.mutate({
        thread_id: activeRatingThread.id,
        rating: pickedRating,
        issue_id: ratedIssueId,
        source: 'roll_offer',
      })
      // The rating committed (including an ambiguous outcome the mutation
      // reconciled): clear the browser selection only for this exact issue
      // (#6493). The catch below keeps the selection on failure.
      pendingSelection?.clearForIssue(ratedIssueId)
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
          last_rolled_die_size: null,
        })
      }

      // Capture the just-rated comic reference before the thread state is cleared
      // so the post-rate notice can offer the clipboard string and the exact
      // cover URL the rating card already loaded (#6111).
      setLastRated({
        title: activeRatingThread.title,
        issueNumber:
          activeRatingThread.next_issue_number ?? activeRatingThread.issue_number ?? '',
        rating: pickedRating,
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
      submitGuardRef.current = false
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  async function handleRefreshThread() {
    try {
      if (!activeRatingThread) return
      // Only the visible pool identity is refreshed here (#6493): the rating
      // counters come from the offer snapshot and are never nulled out by a
      // refresh, so a correction cannot strand the rating in migration. A
      // correction save that mutates server state outside the shared cache
      // helpers invalidates the scoped resources itself.
      const pooled = rollPool?.find((thread) => thread.id === activeRatingThread.id)
      const stored = pendingSelection?.read()
      const storedMatches = stored && stored.threadId === activeRatingThread.id ? stored : null

      setActiveRatingThread({
        ...activeRatingThread,
        title: pooled?.title ?? storedMatches?.title ?? activeRatingThread.title,
        issue_id: pooled?.issue_id ?? storedMatches?.issueId ?? activeRatingThread.issue_id,
        issue_number: pooled?.issue_number ?? storedMatches?.issueNumber ?? activeRatingThread.issue_number,
        issues_remaining: storedMatches?.issuesRemaining ?? activeRatingThread.issues_remaining,
        queue_position: storedMatches?.queuePosition ?? activeRatingThread.queue_position,
        total_issues: storedMatches?.totalIssues ?? activeRatingThread.total_issues,
        reading_progress: storedMatches?.readingProgress ?? activeRatingThread.reading_progress,
        next_issue_id: storedMatches?.nextIssueId ?? activeRatingThread.next_issue_id,
        next_issue_number: storedMatches?.nextIssueNumber ?? activeRatingThread.next_issue_number,
        last_rolled_result: activeRatingThread.last_rolled_result,
      })
    } catch (error: unknown) {
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  /**
   * Leaves the rating view without rating, discarding the in-flight pending
   * selection (#6493).
   *
   * The pending selection is browser-owned now, so clearing it is the whole
   * dismissal: no server request (#4340 retired the route). The
   * cleared store is what makes the exit stick — `useRollPendingSession`
   * rehydrates from the store, and an empty store never reopens the rating
   * view on the next render. This remains the single exit path for the
   * decision card's cancel (issue #2712).
   */
  const handleCancelRating = useCallback(
    async (
      offer?: { threadId: number | null; issueId: number | null } | null,
    ) => {
      if (offer) {
        // A cancelled result screen only clears the offer it was rendered
        // from; a newer pending offer stays intact (#7519).
        if (offer.issueId != null) pendingSelection?.clearForIssue(offer.issueId)
        else if (offer.threadId != null) pendingSelection?.clearForThread(offer.threadId)
      } else {
        pendingSelection?.clear()
      }
      suppressPendingAutoOpenRef.current = true
      submitGuardRef.current = false
      setIsRatingView(false)
      setRolledResult(null)
      setSelectedThreadId(null)
      setActiveRatingThread(null)
      setErrorMessage('')
    },
    [
      pendingSelection,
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
    prediction,
    predictedRating: predictedRatingValue,
    predictionIsPending,
    predictionIsError,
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
