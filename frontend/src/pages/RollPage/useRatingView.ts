import { useReaderContext } from '../../hooks/useReaderContext'
import { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import type { ReadingBoundaryExplanation } from '../../services/api-reading-boundaries'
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
    handleSubmitRating: (finishSession: boolean) => Promise<void>
    handleCancelRating: () => Promise<void>
    handleRefreshThread: (options?: { forceRefresh?: boolean }) => Promise<void>
    enterRatingView: (threadId: number | null, result?: number | null, threadMetadata?: ThreadMetadata | null) => Promise<void>
  }
  snooze: { handleSnooze: () => Promise<void> }
  onResetDice?: () => void
  onReroll?: () => Promise<void>
  rateMutation: { isPending: boolean }
  snoozeMutation: { isPending: boolean }
  rerollMutation?: { isPending: boolean }
  dismissPendingMutation: { isPending: boolean }
  ratingViewTopRef: React.RefObject<HTMLDivElement | null> | null
}

export interface RatingViewData {
  activeRatingThread: RatingThread | null
  /** Manual Read Now reuses this workspace but has no roll offer lifecycle. */
  isManualDirectRead?: boolean
  currentDie: number
  rolledResult: number | null
  rating: number
  predictedDie: number
  errorMessage: string
  rateIsPending: boolean
  snoozeIsPending?: boolean
  rerollIsPending?: boolean
  dismissIsPending: boolean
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
  dismissPendingMutation,
  ratingViewTopRef,
}: UseRatingViewParams): RatingViewData {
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

  const predictedDie = computePredictedDie(currentDie, ratingValue)

  const issuesRemaining = activeRatingThread?.issues_remaining ?? 0

  return {
    activeRatingThread,
    isManualDirectRead: state.manualDirectRead != null,
    currentDie,
    rolledResult,
    rating: ratingValue,
    predictedDie,
    errorMessage,
    rateIsPending: rateMutation.isPending,
    snoozeIsPending: (rerollMutation ?? snoozeMutation).isPending,
    dismissIsPending: dismissPendingMutation.isPending,
    onUpdateRating: rating.updateRatingUI,
    onSubmitRating: rating.handleSubmitRating,
    onSnooze: snooze.handleSnooze,
    onReroll,
    onResetDice,
    rerollIsPending: rerollMutation?.isPending ?? false,
    onCancel: rating.handleCancelRating,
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
