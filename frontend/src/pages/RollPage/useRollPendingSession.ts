import { isUnseenPick } from './useUnseenLanding'
import { useEffect } from 'react'
import type { RollPendingSelection } from '../../state/rollPendingSelection'
import type { RollPoolThread } from '../../types/roll'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { RatingThread } from './types'
import { DEFAULT_ESTIMATE } from './ratingPrediction'

interface UseRollPendingSessionParams {
  state: RollPageState & RollPageStateSetters
  /** Browser-owned pending selection (#6493); null when nothing is rolled. */
  pendingSelection: RollPendingSelection | null
  rollPool: RollPoolThread[]
}

/** Map the browser-owned selection onto the rating-thread shape the page renders. */
export function ratingThreadFromPendingSelection(selection: RollPendingSelection): RatingThread {
  return {
    id: selection.threadId,
    title: selection.title,
    issues_remaining: selection.issuesRemaining,
    queue_position: selection.queuePosition,
    total_issues: selection.totalIssues,
    reading_progress: selection.readingProgress,
    issue_id: selection.issueId,
    issue_number: selection.issueNumber,
    issue_number_alias: selection.issueNumberAlias,
    provider_issue_number: selection.providerIssueNumber,
    next_issue_id: selection.nextIssueId,
    next_issue_number: selection.nextIssueNumber,
    explanation: selection.explanation,
    last_rolled_result: selection.result,
    last_rolled_die_size: selection.dieSize,
  }
}

/**
 * Hydrates the browser-owned pending roll into the rating view whenever one
 * exists (#6493). This is the active-selection recovery boundary: it
 * restores the full rating context from the stored selection (falling back
 * to the visible pool for identity fields the offer did not carry) without
 * issuing any additional request, so a reload or navigation never loses an
 * in-flight read. A cleared selection (rated, snoozed, cancelled or reset)
 * simply leaves the page on the die.
 */
export function useRollPendingSession({ state, pendingSelection, rollPool }: UseRollPendingSessionParams): void {
  const {
    suppressPendingAutoOpenRef,
    selectedThreadId,
    activeRatingThread,
    isRatingView,
    setSelectedThreadId,
    setRolledResult,
    setActiveRatingThread,
    setRating,
    setErrorMessage,
    setIsRatingView,
    setIsActionSheetOpen,
    setIsOverrideOpen,
    setIsDieModalOpen,
  } = state

  useEffect(() => {
    if (suppressPendingAutoOpenRef.current) return
    if (!pendingSelection) return
    // The die shows this pick first; then it opens (#7932).
    if (isUnseenPick(pendingSelection) && !isRatingView) return

    const pendingId = pendingSelection.threadId
    const isCurrentPendingSelection = Number(selectedThreadId) === pendingId
    const hasHydratedPendingMetadata = Boolean(activeRatingThread?.title)

    if (isRatingView && isCurrentPendingSelection && hasHydratedPendingMetadata
      && (pendingSelection.issueId == null || activeRatingThread?.issue_id === pendingSelection.issueId)) return

    const pooled = rollPool.find((thread) => thread.id === pendingId) ?? null
    const pendingResult = pendingSelection.result
    const shouldInitializeRatingView = !isRatingView || !isCurrentPendingSelection

    setSelectedThreadId(pendingId)
    if (pendingResult !== null && pendingResult !== undefined) setRolledResult(pendingResult)
    setActiveRatingThread({
      ...ratingThreadFromPendingSelection(pendingSelection),
      // The offer snapshot is authoritative; the pool only fills identity
      // fields an older stored selection may not carry.
      issue_id: pendingSelection.issueId ?? pooled?.issue_id ?? null,
      issue_number: pendingSelection.issueNumber ?? pooled?.issue_number ?? null,
    })
    if (shouldInitializeRatingView) {
      // A pending read reopens at the 3.5 floor; its prediction replaces that
      // once the affinity read answers, and a reader pick always wins (#7751).
      setRating(DEFAULT_ESTIMATE)
      setErrorMessage('')
      setIsRatingView(true)
    }
    setIsActionSheetOpen(false)
    setIsOverrideOpen(false)
    setIsDieModalOpen(false)
  }, [
    pendingSelection,
    rollPool,
    activeRatingThread,
    isRatingView,
    selectedThreadId,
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
  ])
}
