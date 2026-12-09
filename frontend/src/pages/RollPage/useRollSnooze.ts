import { queryClient } from '../../query/queryClient'
import { applyRecoveredRollOffer, invalidateRollResources } from '../../query/cacheEffects'
import { protectedRollMutationApi } from '../../services/protectedRollMutationApi'
import {
  clearRollPendingSelection,
  useOptionalAuthUserId,
} from '../../state/rollPendingSelection'
import {
  isAmbiguousNetworkFailure,
  reconcileAmbiguousRollOffer,
} from '../../hooks/rollMutationReconciliation'
import { getApiErrorDetail } from '../../utils/apiError'
import type { RollResponse } from '../../types'
import type { RollUnsnoozeResponse } from '../../services/apiTypes'
import type { ThreadMetadata } from './types'
import type { SnoozeMutationOutcome } from '../../hooks/useSnooze'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'

interface UseRollSnoozeParams {
  state: RollPageState & RollPageStateSetters
  snoozeMutation: {
    mutate: (expectedPendingThreadId?: number) => Promise<SnoozeMutationOutcome>
    hasRefreshError?: boolean
    refreshError?: unknown
    retryRefresh?: () => Promise<boolean>
  }
  rerollMutation?: { mutate: (expectedPendingThreadId?: number) => Promise<RollResponse> }
  unsnoozeMutation: { mutate: (threadId: number) => Promise<RollUnsnoozeResponse> }
  enterRatingView?: (
    threadId: number | null,
    result?: number | null,
    threadMetadata?: ThreadMetadata | null,
  ) => Promise<void>
  /**
   * Reports that the committed snooze could not refresh authoritative Roll
   * state. The page owns a visible recovery surface (a toast with a
   * refresh-only retry), because the rating view closes as soon as the snooze
   * commits and can no longer show its own error line.
   */
  onRefreshFailed?: (refreshError: unknown) => void
}

/**
 * Owns the retained snooze feature. Snoozing from the rating view closes the
 * rating session, while unsnoozing from the pool restores an eligible thread.
 * The successful snooze mutation is the single owner of the authoritative
 * bootstrap refresh, so this hook never issues a second network refresh for the
 * same success.
 */
export function useRollSnooze({
  state,
  snoozeMutation,
  rerollMutation,
  unsnoozeMutation,
  enterRatingView,
  onRefreshFailed,
}: UseRollSnoozeParams) {
  const userId = useOptionalAuthUserId()
  const {
    setIsRolling,
    setIsRatingView,
    setRolledResult,
    setSelectedThreadId,
    setActiveRatingThread,
    setErrorMessage,
  } = state

  async function handleUnsnooze(threadId: number) {
    try {
      // The mutation removes the snooze server-side, clears the browser
      // cookie, and its onSuccess refreshes bootstrap and die state.
      await unsnoozeMutation.mutate(threadId)
      setErrorMessage('')
    } catch (error) {
      console.error('Unsnooze failed:', error)
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  /**
   * One Roll/Reroll action from the rating view: the Rust offer records the
   * pending snooze and selects the next offer in a single command. The
   * refreshed bootstrap rehydrates the next rating view.
   */
  async function handleReroll() {
    if (!rerollMutation) return
    const expectedPendingThreadId = state.activeRatingThread?.id ?? undefined
    try {
      const response = await rerollMutation.mutate(expectedPendingThreadId)
      if (enterRatingView) {
        // Use the offer response directly so a failed background refresh cannot
        // leave the just-snoozed thread open in the rating view.
        await enterRatingView(response.thread_id, response.result, response)
      } else {
        await invalidateRollResources(queryClient)
        setIsRolling(false)
        setIsRatingView(false)
        setRolledResult(null)
        setSelectedThreadId(null)
        setActiveRatingThread(null)
      }
      setErrorMessage('')
    } catch (error: unknown) {
      if (
        expectedPendingThreadId !== undefined
        && isAmbiguousNetworkFailure(error)
      ) {
        try {
          const recovered = await reconcileAmbiguousRollOffer(
            expectedPendingThreadId,
            protectedRollMutationApi,
            () => applyRecoveredRollOffer(queryClient),
          )
          if (recovered.committed) {
            // The scoped snapshot proved the snooze committed. The passed
            // series is no longer the pending selection; when the snapshot
            // names the replacement winner, seed and enter it directly so
            // the reader lands on the committed offer (#6029).
            clearRollPendingSelection(userId, { threadId: expectedPendingThreadId })
            await invalidateRollResources(queryClient)
            const winner = recovered.snapshot.dieState.last_roll
            const winnerCard = winner?.issue_id != null
              ? recovered.snapshot.cards.find((card) => card.issue_id === winner.issue_id)
              : undefined
            if (winner?.thread_id != null && winnerCard?.thread_title && enterRatingView) {
              await enterRatingView(winner.thread_id, winner.result ?? null, {
                id: winner.thread_id,
                title: winnerCard?.thread_title ?? '',
                issue_id: winner.issue_id ?? winnerCard?.issue_id ?? null,
                issue_number: winner.issue_number ?? winnerCard?.issue_number ?? null,
                issues_remaining: 0,
                queue_position: 0,
                total_issues: null,
                reading_progress: null,
                last_rolled_result: winner.result ?? null,
              })
            } else {
              setIsRolling(false)
              setIsRatingView(false)
              setRolledResult(null)
              setSelectedThreadId(null)
              setActiveRatingThread(null)
            }
            setErrorMessage('')
            return
          }
        } catch (recoveryError: unknown) {
          setErrorMessage(
            `Roll Again may have committed, but its state could not be refreshed. ${getApiErrorDetail(recoveryError)}`,
          )
          return
        }
      }
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  async function handleSnooze() {
    try {
      const expectedId = state.activeRatingThread?.id
      const outcome = await snoozeMutation.mutate(expectedId)
      setIsRolling(false)
      setIsRatingView(false)
      setRolledResult(null)
      setSelectedThreadId(null)
      setActiveRatingThread(null)
      // The mutation already published authoritative state when its bounded
      // refresh succeeded. When it exhausted those attempts the reader would
      // otherwise be looking at a closed rating view over a stale pool, so the
      // failure is surfaced with a refresh-only retry instead of a second
      // network refresh from this caller.
      if (!outcome.refreshed) {
        if (onRefreshFailed) {
          onRefreshFailed(outcome.refreshError)
        } else {
          setErrorMessage(getApiErrorDetail(outcome.refreshError))
        }
      }
    } catch (error: unknown) {
      const errorDetail = getApiErrorDetail(error)
      if (errorDetail.includes('No pending thread to snooze')) {
        // Bounded reconciliation: if backend says no pending thread,
        // the current rating view is stale. Clear it.
        setIsRolling(false)
        setIsRatingView(false)
        setRolledResult(null)
        setSelectedThreadId(null)
        setActiveRatingThread(null)
      } else {
        setErrorMessage(errorDetail)
      }
    }
  }

  return {
    handleUnsnooze,
    handleSnooze,
    handleReroll,
    retryRefresh: snoozeMutation.retryRefresh,
    hasRefreshError: snoozeMutation.hasRefreshError ?? false,
    refreshError: snoozeMutation.refreshError,
  }
}
