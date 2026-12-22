import { useLikedThreshold } from '../../hooks/useLikedThreshold'
import { useReaderContext } from '../../hooks/useReaderContext'
import { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import type { ReadingBoundaryExplanation } from '../../services/api-reading-boundaries'
import type { IssueAffinityResponse } from '../../services/api-issues'
import { computePredictedDie } from './utils'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { RatingThread, ThreadMetadata } from './types'
import type { ConnectedThreadInfo, ReaderContextResponse } from '../../types'
import type { ReadingOrder } from '../../services/api-reading-orders'

interface UseRatingViewParams {
  state: RollPageState & RollPageStateSetters
  currentDie: number
  readerContextRequested: boolean
  readingContextRequested: boolean
  readingBoundariesRequested: boolean
  readingOrders: ReadingOrder[]
  connectedThreads: ConnectedThreadInfo[]
  onShowContext: () => void
  onShowBoundaries: () => void
  readingOrdersIsLoading: boolean
  readingOrdersError: Error | null
  connectedThreadsIsLoading: boolean
  connectedThreadsError: Error | null
  rating: {
    updateRatingUI: (value: string) => void
    handleSubmitRating: (finishSession: boolean, issueId?: number | null) => Promise<void>
    handleCancelRating: (offer?: { threadId: number | null; issueId: number | null } | null) => Promise<void>
    handleRefreshThread: (options?: { forceRefresh?: boolean }) => Promise<void>
    enterRatingView: (threadId: number | null, result?: number | null, threadMetadata?: ThreadMetadata | null) => Promise<void>
    prediction?: IssueAffinityResponse
    predictedRating?: number | null
    predictionIsPending?: boolean
    predictionIsError?: boolean
  }
  snooze: { handleSnooze: (threadId?: number) => Promise<void> }
  onResetDice?: () => void
  onReroll?: (threadId: number) => Promise<void>
  rerollInFlight?: boolean
  rateMutation: { isPending: boolean }
  snoozeMutation: { isPending: boolean }
  rerollMutation?: { isPending: boolean }
  ratingViewTopRef: React.RefObject<HTMLDivElement | null> | null
}

export interface RatingViewData {
  activeRatingThread: RatingThread | null
  currentDie: number
  rolledResult: number | null
  /** The reader's pick; null until they choose a value for this rating. */
  rating: number | null
  predictedDie: number
  /** The affinity prediction shown beside the rating it seeds (#7751). */
  prediction?: IssueAffinityResponse
  predictedRating?: number | null
  predictionIsPending?: boolean
  predictionIsError?: boolean
  errorMessage: string
  rateIsPending: boolean
  snoozeIsPending?: boolean
  rerollIsPending?: boolean
  onUpdateRating: (value: string) => void
  onSubmitRating: (finishSession: boolean) => void
  onSnooze?: () => void
  onResetDice?: () => void
  onReroll?: () => Promise<void>
  onCancel: () => void
  onRefreshThread: (options?: { forceRefresh?: boolean }) => Promise<void> | void
  readerContext: ReaderContextResponse | null
  readingBoundary?: ReadingBoundaryExplanation
  readingBoundaryPending?: boolean
  readingBoundaryError?: boolean
  onRetryBoundaries?: () => void
  isReaderContextLoading: boolean
  readerContextError: Error | null
  ratingViewTopRef: React.RefObject<HTMLDivElement | null> | null
  issuesRemaining: number
  readingContextRequested: boolean
  readingBoundariesRequested: boolean
  readingOrders: ReadingOrder[]
  connectedThreads: ConnectedThreadInfo[]
  onShowContext: () => void
  onShowBoundaries: () => void
  readingOrdersIsLoading: boolean
  readingOrdersError: Error | null
  connectedThreadsIsLoading: boolean
  connectedThreadsError: Error | null
}

/**
 * Colocates server-derived rating context for RatingView.
 *
 * Moves the useReaderContext call from RollPage into this hook,
 * computing the rating-issue ID from the active thread and the
 * reader-context-requested flag from useRollRating. This reduces
 * RatingView's prop surface from 20+ individual props to a single
 * data object consumed by the hook.
 *
 * The optional reading-detail request scopes and their bounded
 * loading/error state are passed through untouched, so the Reading
 * Context and Reading Boundaries cards can render their own local
 * state without reaching back into the page or the global rating
 * error channel.
 */
export function useRatingView({
  state,
  currentDie,
  readerContextRequested,
  readingContextRequested,
  readingBoundariesRequested,
  readingOrders,
  connectedThreads,
  onShowContext,
  onShowBoundaries,
  readingOrdersIsLoading,
  readingOrdersError,
  connectedThreadsIsLoading,
  connectedThreadsError,
  rating,
  snooze,
  onReroll,
  onResetDice,
  rateMutation,
  snoozeMutation,
  rerollMutation,
  rerollInFlight = false,
  ratingViewTopRef,
}: UseRatingViewParams): RatingViewData {
  // The predicted die only shows inside the rating panel, so the read waits for
  // it instead of joining Roll's mount set (#4276).
  const likedThreshold = useLikedThreshold({ enabled: state.activeRatingThread != null })
  const {
    activeRatingThread,
    rolledResult,
    rating: ratingValue,
    errorMessage,
  } = state

  const ratingIssueId =
    activeRatingThread?.issue_id ?? activeRatingThread?.next_issue_id ?? null
  const boundaryQuery = useReadingBoundaries(activeRatingThread ? [activeRatingThread.id] : [], readingBoundariesRequested)

  const {
    context: readerContext,
    isLoading: isReaderContextLoading,
    error: readerContextError,
  } = useReaderContext(ratingIssueId, readerContextRequested)

  const predictedDie = computePredictedDie(currentDie, ratingValue, likedThreshold)

  const issuesRemaining = activeRatingThread?.issues_remaining ?? 0

  const offerThreadId = activeRatingThread?.id ?? null
  const offerTarget = offerThreadId != null
    ? { threadId: offerThreadId, issueId: ratingIssueId }
    : null

  return {
    activeRatingThread,
    currentDie,
    rolledResult,
    rating: ratingValue,
    predictedDie,
    prediction: rating.prediction,
    predictedRating: rating.predictedRating ?? null,
    predictionIsPending: rating.predictionIsPending ?? false,
    predictionIsError: rating.predictionIsError ?? false,
    errorMessage,
    rateIsPending: rateMutation.isPending,
    snoozeIsPending: (rerollMutation ?? snoozeMutation).isPending,
    onUpdateRating: rating.updateRatingUI,
    // Every result-screen action is bound at render time to the exact offer
    // this screen was drawn from (#7519): Save, Cancel, Snooze and Roll Again
    // never read a newer pending selection at click time.
    onSubmitRating: (finishSession: boolean) => {
      void rating.handleSubmitRating(finishSession, ratingIssueId)
    },
    onSnooze: offerThreadId != null
      ? () => { void snooze.handleSnooze(offerThreadId) }
      : undefined,
    onReroll: onReroll && offerThreadId != null
      ? () => onReroll(offerThreadId)
      : undefined,
    onResetDice,
    rerollIsPending: (rerollMutation?.isPending ?? false) || rerollInFlight,
    onCancel: () => { void rating.handleCancelRating(offerTarget) },
    onRefreshThread: rating.handleRefreshThread,
    readerContext,
    readingBoundary: activeRatingThread ? boundaryQuery.data?.threads[activeRatingThread.id] : undefined,
    readingBoundaryPending: readingBoundariesRequested && boundaryQuery.isPending,
    readingBoundaryError: boundaryQuery.isError,
    onRetryBoundaries: () => { void boundaryQuery.refetch() },
    isReaderContextLoading,
    readerContextError: readerContextError ?? null,
    ratingViewTopRef,
    issuesRemaining,
    readingContextRequested,
    readingBoundariesRequested,
    readingOrders,
    connectedThreads,
    onShowContext,
    onShowBoundaries,
    readingOrdersIsLoading,
    readingOrdersError,
    connectedThreadsIsLoading,
    connectedThreadsError,
  }
}
