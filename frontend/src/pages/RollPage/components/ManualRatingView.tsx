import { useRef, useState } from 'react'
import { useComicIssueActions } from '../../../hooks/useComicIssueActions'
import { useLikedThreshold } from '../../../hooks/useLikedThreshold'
import { useConnectedThreads, useReaderContext, useReadingOrdersForThread } from '../../../hooks/useReaderContext'
import { useReadingBoundaries } from '../../../hooks/useReadingBoundaries'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { Issue } from '../../../types'
import { ratingSaveError } from '../ratingSaveError'
import type { RatingThread } from '../types'
import { computePredictedDie } from '../utils'
import { RatingView } from './RatingView'

interface ManualRatingViewProps {
  issue: Issue
  card: IssueCard | null
  threadTitle: string
  currentDie: number
  onClose: () => void
  onBusy: (busy: boolean) => void
  /**
   * Called with the exact issue id after a successful direct read/rating
   * save (#6493). The page clears the browser pending selection only when
   * this issue is the pending issue; an unrelated direct read keeps it.
   */
  onSaved?: (issueId: number) => void
  /** Opens the existing manual series picker from the result's Manage menu. */
  onOpenOverride?: () => void
}

/**
 * Same Rate workspace as a rolled result — one comic identity, one cover,
 * the same decision card and reading context in the same two-region tracks —
 * but a direct issue intent never enters the offer lifecycle. The manual
 * pick keeps its genuinely different action (the owned-issue picker, plus no
 * reroll); the rolled result keeps its roll-specific ones. No fake roll is
 * played for a manual selection.
 */
export function ManualRatingView({ issue, card, threadTitle, currentDie, onClose, onBusy, onSaved, onOpenOverride }: ManualRatingViewProps) {
  // A saved rating still loads and displays; an unrated issue starts empty and
  // the reader must pick a value before saving (#7506).
  const [rating, setRating] = useState<number | null>(card?.rating ?? null)
  // #8338: a manual save is a real rating, so the workspace shows the same die
  // prediction a rolled result shows. The threshold read is shared with the
  // decision card's liked-line cache (#4276).
  const likedThreshold = useLikedThreshold()
  const [readingContextRequested, setReadingContextRequested] = useState(false)
  const [readingBoundariesRequested, setReadingBoundariesRequested] = useState(false)
  const saving = useRef(false)
  const actions = useComicIssueActions(issue.id)
  const context = useReaderContext(issue.id, readingContextRequested)
  const orders = useReadingOrdersForThread(issue.thread_id, readingContextRequested)
  const connected = useConnectedThreads(issue.thread_id, readingContextRequested)
  const boundaries = useReadingBoundaries([issue.thread_id], readingBoundariesRequested)
  const activeRatingThread: RatingThread = {
    id: issue.thread_id,
    title: threadTitle,
    issues_remaining: 0,
    queue_position: 0,
    total_issues: null,
    reading_progress: null,
    issue_id: issue.id,
    issue_number: String(issue.issue_number),
    issue_number_alias: card?.issue_number_alias ?? null,
    provider_issue_number: card?.provider_issue_number ?? null,
    next_issue_id: null,
    next_issue_number: null,
    last_rolled_result: null,
  }

  async function save() {
    if (rating === null) return
    if (saving.current) return
    saving.current = true
    onBusy(true)
    try {
      if (issue.status === 'read') await actions.updateRating(rating)
      else await actions.markReadAndRate(rating)
      // Only reached on success; a failed save keeps any pending selection.
      onSaved?.(issue.id)
      onClose()
    } catch {
      // The shared hook retains the idempotency key and exposes a retryable error.
    } finally {
      saving.current = false
      onBusy(false)
    }
  }

  return (
    <RatingView manual phoneBackClearance coverUrl={card?.cover_image_url} alreadyRead={issue.status === 'read'} onOpenOverride={onOpenOverride} data={{
        activeRatingThread,
        currentDie,
        rolledResult: null,
        rating,
        predictedDie: computePredictedDie(currentDie, rating, likedThreshold),
        predictionIsPending: false,
        predictionIsError: false,
        errorMessage: actions.isError ? ratingSaveError(actions.error) : '',
        rateIsPending: actions.isPending,
        onUpdateRating: (value) => setRating(Number(value)),
        onSubmitRating: () => { void save() },
        onCancel: () => { if (!saving.current) onClose() },
        onRefreshThread: () => { if (readingContextRequested) context.refetch() },
        readerContext: context.context,
        isReaderContextLoading: context.isLoading,
        readerContextError: context.error,
        ratingViewTopRef: null,
        issuesRemaining: 0,
        readingContextRequested,
        readingBoundariesRequested,
        readingOrders: orders.readingOrders,
        connectedThreads: connected.connectedThreads,
        readingOrdersIsLoading: readingContextRequested && orders.isPending,
        readingOrdersError: orders.error,
        connectedThreadsIsLoading: readingContextRequested && connected.isPending,
        connectedThreadsError: connected.error,
        readingBoundary: boundaries.data?.threads[issue.thread_id],
        readingBoundaryPending: readingBoundariesRequested && boundaries.isPending,
        readingBoundaryError: boundaries.isError,
        onRetryBoundaries: () => { void boundaries.refetch() },
        onShowContext: () => setReadingContextRequested(true),
        onShowBoundaries: () => setReadingBoundariesRequested(true),
      }} />
  )
}
