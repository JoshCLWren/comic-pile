import { useCallback, useContext, useMemo } from 'react'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { queryClient } from '../../query/queryClient'
import { AuthContext } from '../../contexts/AuthContext'
import {
  clearRollPendingSelectionForIssue,
  useRollPendingSelection,
  type RollPendingUserId,
} from '../../state/rollPendingSelection'

/**
 * Sessionless Roll state the Queue reads: the pending roll and the snoozed
 * series. The pending thread now comes from the browser-owned pending store
 * (#6493/#6494), partitioned by the signed-in user and synced across tabs, so
 * Queue and Roll agree on the same pending issue without reading the server
 * pending pointer. The complete snoozed id list still comes from the Roll
 * bootstrap.
 */
export interface QueueRollState {
  /** Browser-owned pending selection's thread id (null when nothing is pending). */
  pendingThreadId: number | null
  /** Complete set of snoozed series ids (not the 20-row display summary). */
  snoozed_thread_ids: number[]
}

interface UseRollPendingSyncParams {
  rollBootstrap: RollBootstrapResponse | null | undefined
  /** Partition key for the browser-owned pending store. Defaults to the
   * signed-in user's id (auth identity first, Bootstrap's user id while auth
   * settles). */
  userId?: RollPendingUserId
  refetchQueue: () => Promise<void>
}

interface UseRollPendingSyncResult {
  rollState: QueueRollState | undefined
  onUpdated: () => Promise<void>
  onRefetchRollState: () => Promise<void>
  /** Resolved partition key for the browser-owned pending store. */
  userId: RollPendingUserId
  /** Clears the browser-owned pending selection when Queue saves the exact
   * pending issue; every other Queue action leaves it alone (#6493/#6494). */
  onIssueSaved: (issueId: number) => void
}

export function useRollPendingSync({
  rollBootstrap,
  userId: userIdParam,
  refetchQueue,
}: UseRollPendingSyncParams): UseRollPendingSyncResult {
  // Browser-owned pending selection (#6493/#6494): partitioned by the
  // signed-in user's id (auth identity first, Bootstrap's user id while auth
  // settles), the store is the pending source of truth for both Roll and
  // Queue. A null selection means nothing is pending, which is authoritative.
  const auth = useContext(AuthContext)
  const userId: RollPendingUserId = userIdParam ?? auth?.user?.id ?? rollBootstrap?.user_id ?? null
  const pendingSelection = useRollPendingSelection(userId)

  const rollState = useMemo<QueueRollState | undefined>(() => {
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

  // A Queue Read Now / Rate on the pending issue clears the browser-owned
  // selection (and with it the pending issue on the Roll page too).
  const onIssueSaved = useCallback(
    (issueId: number) => { clearRollPendingSelectionForIssue(userId, issueId) },
    [userId],
  )

  return { rollState, onUpdated, onRefetchRollState, userId, onIssueSaved }
}
