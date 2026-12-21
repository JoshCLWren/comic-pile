import { queryClient } from '../../query/queryClient'
import { applyRecoveredRollOffer } from '../../query/rollCacheEffects'
import {
  isAmbiguousNetworkFailure,
  reconcileAmbiguousRollOffer,
  seedRollPendingSelectionFromLastRoll,
} from '../../hooks/rollMutationReconciliation'
import { getApiErrorDetail } from '../../utils/apiError'
import type { RollResponse } from '../../types'
import type { RollUnsnoozeResponse } from '../../services/apiTypes'
import type { ThreadMetadata } from './types'
import type { SnoozeMutationOutcome } from '../../hooks/useSnooze'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import { ratingThreadFromPendingSelection } from './useRollPendingSession'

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
   * Browser-owned pending selection (#6493): a committed reroll seeds the
   * next offer, a committed snooze clears the snoozed series, and ambiguous
   * recovery reads the selection the reconciler seeded.
   */
  pendingSelection?: RollPendingSelectionController | null
  refetchRollPool: () => Promise<void>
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
  pendingSelection,
  refetchRollPool,
  onRefreshFailed,
}: UseRollSnoozeParams) {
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
      // cookie, and its onSuccess refreshes bootstrap and die state. A
      // restored pending roll seeds the browser selection (#6493).
      const restored = await unsnoozeMutation.mutate(threadId)
      if (restored?.restored) pendingSelection?.seedFromOffer(restored)
      setErrorMessage('')
    } catch (error) {
      console.error('Unsnooze failed:', error)
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  /**
   * One Roll/Reroll action from the rating view: the Rust offer records the
   * pending snooze and selects the next offer in a single command. Roll Again
   * must name the offer it passes; an unnamed offer is a fresh Roll (#4340).
   */
  async function handleReroll(passedThreadId?: number) {
    if (!rerollMutation) return
    // A result-screen action names the offer it was rendered from (#7519);
    // only legacy callers without an explicit offer fall back to current state.
    const expectedPendingThreadId =
      passedThreadId ?? state.activeRatingThread?.id ?? pendingSelection?.read()?.threadId ?? undefined
    try {
      const response = await rerollMutation.mutate(expectedPendingThreadId)
      // Seed the next offer so a reload restores it (#6493); this replaces
      // the snoozed series' selection in the same write.
      pendingSelection?.seedFromOffer(response)
      if (enterRatingView) {
        // Use the offer response directly so a failed background refresh cannot
        // leave the just-snoozed thread open in the rating view.
        await enterRatingView(response.thread_id, response.result, response)
      } else {
        await refetchRollPool()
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
            queryClient,
            { onCommitted: () => applyRecoveredRollOffer(queryClient) },
          )
          if (recovered.committed) {
            // The lost offer moved the pending series, so the stored browser
            // selection still names the passed one. Replace it with the winner
            // the newest roll event names; without one, return to the
            // refreshed Roll faces instead of reopening the passed series.
            pendingSelection?.clearForThread(expectedPendingThreadId)
            const seeded = pendingSelection
              ? seedRollPendingSelectionFromLastRoll(queryClient, pendingSelection.userId)
              : null
            if (seeded && enterRatingView) {
              await enterRatingView(
                seeded.threadId,
                seeded.result,
                ratingThreadFromPendingSelection(seeded),
              )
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

  async function handleSnooze(passedThreadId?: number) {
    try {
      const expectedId = passedThreadId ?? state.activeRatingThread?.id
      const outcome = await snoozeMutation.mutate(expectedId)
      // The snooze consumed the pending series: clear its browser selection
      // (#6493). A failed snooze throws below and keeps the selection.
      if (expectedId != null) pendingSelection?.clearForThread(expectedId)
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
        // the current rating view is stale. Clear it and its selection.
        if (state.activeRatingThread?.id != null) {
          pendingSelection?.clearForThread(state.activeRatingThread.id)
        }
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
