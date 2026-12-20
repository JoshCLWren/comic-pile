import { queryClient } from '../../query/queryClient'
import { applyRecoveredRollOffer } from '../../query/rollCacheEffects'
import {
  reconcileAmbiguousRollOffer,
  seedRollPendingSelectionFromLastRoll,
} from '../../hooks/rollMutationReconciliation'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import { ratingThreadFromPendingSelection } from './useRollPendingSession'
import type { ThreadMetadata } from './types'

type EnterRatingView = (
  threadId: number | null,
  result?: number | null,
  metadata?: ThreadMetadata | null,
) => Promise<void>

interface RollRecoveryContext {
  pendingSelection?: RollPendingSelectionController | null
  enterRatingView: EnterRatingView
}

/**
 * Reopen the offer that is already pending after an ambiguous roll failure:
 * the browser-owned selection first, then the newest committed roll event.
 */
export async function recoverPendingRollOffer(
  { pendingSelection, enterRatingView }: RollRecoveryContext,
  refetchRollPool: () => Promise<void>,
): Promise<boolean> {
  // Steady state: the browser-owned selection is the pending source (#6493).
  const current = pendingSelection?.read() ?? pendingSelection?.selection ?? null
  if (current) {
    enterRatingView(current.threadId, current.result, ratingThreadFromPendingSelection(current))
    return true
  }
  // Ambiguous-response recovery only: refetch the scoped resources, then let
  // the newest roll event in die-state name the winner the lost offer chose.
  await refetchRollPool()
  const seeded = pendingSelection
    ? seedRollPendingSelectionFromLastRoll(queryClient, pendingSelection.userId)
    : null
  if (!seeded) return false
  enterRatingView(seeded.threadId, seeded.result, ratingThreadFromPendingSelection(seeded))
  return true
}

/**
 * Reconcile a Roll Again whose response was lost. Only a committed write may
 * reopen Rate, and only for the winner the committed offer actually chose.
 */
export async function recoverCommittedReroll(
  { pendingSelection, enterRatingView }: RollRecoveryContext,
  passedThreadId: number,
): Promise<boolean> {
  const outcome = await reconcileAmbiguousRollOffer(passedThreadId, queryClient, {
    onCommitted: () => applyRecoveredRollOffer(queryClient),
  })
  if (!outcome.committed) return false
  pendingSelection?.clearForThread(passedThreadId)
  const winner = pendingSelection
    ? seedRollPendingSelectionFromLastRoll(queryClient, pendingSelection.userId)
    : null
  if (!winner) return false
  await enterRatingView(winner.threadId, winner.result, ratingThreadFromPendingSelection(winner))
  return true
}
