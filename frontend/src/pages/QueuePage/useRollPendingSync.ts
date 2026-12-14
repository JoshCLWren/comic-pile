import { useCallback, useContext, useMemo } from 'react'
import { AuthContext } from '../../contexts/AuthContext'
import { queryClient } from '../../query/queryClient'
import { refetchRollScopedResources } from '../../query/rollCacheEffects'
import { useRollPendingSelection, type RollPendingUserId } from '../../state/rollPendingSelection'

/**
 * Sessionless Roll state the Queue reads.
 *
 * The pending series is the browser-owned Roll pending selection (#6493),
 * partitioned by the signed-in user and synced across tabs, so the Queue and
 * the Roll page agree on the same pending issue with no server pointer. The
 * complete snoozed id list is the browser-owned snooze cookie.
 */
export interface QueueRollState {
  /** Pending series id from the browser-owned store, or null when nothing is pending. */
  pendingThreadId: number | null
  /** Complete set of snoozed series ids (not a 20-row display summary). */
  snoozed_thread_ids: number[]
}

interface UseRollPendingSyncParams {
  /** Browser-owned temporary snoozed series ids (the complete list). */
  snoozedThreadIds: readonly number[]
  refetchQueue: () => Promise<void>
  /** Partition override for the browser-owned pending store. */
  userId?: RollPendingUserId
}

interface UseRollPendingSyncResult {
  /**
   * Partition key the pending store is read with. Row actions write the same
   * partition, so a Queue snooze and the Queue's own pending read can never
   * disagree about whose selection it is.
   */
  pendingUserId: RollPendingUserId
  rollState: QueueRollState
  onUpdated: () => Promise<void>
  /** Refreshes the scoped Roll resources after a thread edit. */
  onRefetchRollState: () => Promise<void>
}

export function useRollPendingSync({
  snoozedThreadIds,
  userId,
  refetchQueue,
}: UseRollPendingSyncParams): UseRollPendingSyncResult {
  const auth = useContext(AuthContext)
  const pendingUserId = userId ?? auth?.user?.id ?? null
  // The store is the pending source of truth for Roll and Queue alike, so a
  // selection a Roll offer wrote is visible here in the same tab and, through
  // the storage event, in a second tab.
  const pendingSelection = useRollPendingSelection(pendingUserId)

  const rollState = useMemo<QueueRollState>(() => ({
    pendingThreadId: pendingSelection?.threadId ?? null,
    snoozed_thread_ids: [...snoozedThreadIds],
  }), [snoozedThreadIds, pendingSelection])

  const onUpdated = useCallback(async () => {
    await refetchQueue()
  }, [refetchQueue])

  const onRefetchRollState = useCallback(async () => {
    await refetchRollScopedResources(queryClient)
  }, [])

  return { pendingUserId, rollState, onUpdated, onRefetchRollState }
}
