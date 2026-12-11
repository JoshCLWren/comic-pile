import { useCallback, useContext, useMemo } from 'react'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { AuthContext } from '../../contexts/AuthContext'
import { queryClient } from '../../query/queryClient'
import { useRollPendingSelection, type RollPendingUserId } from '../../state/rollPendingSelection'

/**
 * Sessionless Roll state the Queue reads.
 *
 * The pending series is the browser-owned Roll pending selection (#6493),
 * partitioned by the signed-in user and synced across tabs, so the Queue and
 * the Roll page agree on the same pending issue with no server pointer. The
 * complete snoozed id list still comes from the Roll bootstrap until #6498
 * retires that client.
 */
export interface QueueRollState {
  /** Pending series id from the browser-owned store, or null when nothing is pending. */
  pendingThreadId: number | null
  /** Complete set of snoozed series ids (not the 20-row display summary). */
  snoozed_thread_ids: number[]
}

interface UseRollPendingSyncParams {
  rollBootstrap: RollBootstrapResponse | null | undefined
  refetchQueue: () => Promise<void>
  /**
   * Partition override for the browser-owned pending store. Production resolves
   * the signed-in user's id from AuthContext and falls back to Bootstrap's user
   * id only while auth settles (#6493); tests inject a deterministic key.
   */
  userId?: RollPendingUserId
}

interface UseRollPendingSyncResult {
  /**
   * Partition key the pending store is read with. Row actions write the same
   * partition, so a Queue snooze and the Queue's own pending read can never
   * disagree about whose selection it is.
   */
  pendingUserId: RollPendingUserId
  rollState: QueueRollState | undefined
  onUpdated: () => Promise<void>
  /** Refreshes the Bootstrap-owned snoozed list after a thread edit. */
  onRefetchRollState: () => Promise<void>
}

export function useRollPendingSync({
  rollBootstrap,
  userId,
  refetchQueue,
}: UseRollPendingSyncParams): UseRollPendingSyncResult {
  const auth = useContext(AuthContext)
  const pendingUserId = userId ?? auth?.user?.id ?? rollBootstrap?.user_id ?? null
  // The store is the pending source of truth for Roll and Queue alike, so a
  // selection a Roll offer wrote is visible here in the same tab and, through
  // the storage event, in a second tab.
  const pendingSelection = useRollPendingSelection(pendingUserId)

  const rollState = useMemo<QueueRollState | undefined>(() => {
    // Bootstrap still settles the snoozed list, so nothing is derived until it
    // resolves; the pending selection itself is already authoritative.
    if (rollBootstrap == null) return undefined
    // `snoozed_threads` is capped at 20 display rows; the id list is complete.
    // The summary ids are merged for payloads that predate the id list.
    const snoozedIds = new Set<number>(rollBootstrap.snoozed_thread_ids ?? [])
    for (const thread of rollBootstrap.snoozed_threads ?? []) snoozedIds.add(thread.id)
    return {
      pendingThreadId: pendingSelection?.threadId ?? null,
      snoozed_thread_ids: Array.from(snoozedIds),
    }
  }, [rollBootstrap, pendingSelection])

  const onUpdated = useCallback(async () => {
    await refetchQueue()
    if (rollBootstrap) {
      await queryClient.refetchQueries({ queryKey: ['roll', 'bootstrap'] })
    }
  }, [refetchQueue, rollBootstrap])

  const onRefetchRollState = useCallback(async () => {
    await queryClient.refetchQueries({ queryKey: ['roll', 'bootstrap'] })
  }, [])

  return { pendingUserId, rollState, onUpdated, onRefetchRollState }
}
