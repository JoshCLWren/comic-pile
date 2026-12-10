import { useCallback, useContext, useMemo } from 'react'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { AuthContext } from '../../contexts/AuthContext'
import { queryClient } from '../../query/queryClient'
import {
  clearRollPendingSelectionForIssue,
  useRollPendingSelection,
} from '../../state/rollPendingSelection'
import type { RollPendingUserId } from '../../state/rollPendingSelection'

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
  /**
   * Optional partition override. Production resolves the signed-in user's id
   * from AuthContext, falling back to Bootstrap's user id while auth settles
   * (#6493/#6494); tests inject a deterministic key.
   */
  userId?: RollPendingUserId
  refetchQueue: () => Promise<void>
}

interface UseRollPendingSyncResult {
  /** Partition key the browser-owned pending store was read with. */
  pendingUserId: RollPendingUserId
  rollState: QueueRollState | undefined
  onUpdated: () => Promise<void>
  onRefetchRollState: () => Promise<void>
  /** Clear the pending selection only when the saved issue is that exact issue. */
  onIssueSaved: (issueId: number) => void
}

export function useRollPendingSync({
  rollBootstrap,
  userId,
  refetchQueue,
}: UseRollPendingSyncParams): UseRollPendingSyncResult {
  const auth = useContext(AuthContext)
  const pendingUserId = userId ?? auth?.user?.id ?? rollBootstrap?.user_id ?? null
  // Browser-owned pending selection (#6493): the store is the pending source
  // of truth for both Roll and Queue. A null selection means nothing is
  // pending, which is authoritative.
  const pendingSelection = useRollPendingSelection(pendingUserId)

  const rollState = useMemo<QueueRollState | undefined>(() => {
    // Derive pendingThreadId from the browser-owned store even when bootstrap is
    // null/undefined (loading or failed). The snoozed id list still requires the
    // bootstrap payload; we return an empty array as a safe fallback. This keeps
    // pending-aware UI (snooze gating, pending card) alive during a bootstrap outage.
    if (rollBootstrap == null) {
      return {
        pendingThreadId: pendingSelection?.threadId ?? null,
        snoozed_thread_ids: [],
      }
    }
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
  // selection (so Roll clears too); every other Queue action leaves it alone.
  const onIssueSaved = useCallback(
    (issueId: number) => { clearRollPendingSelectionForIssue(pendingUserId, issueId) },
    [pendingUserId],
  )

  return { pendingUserId, rollState, onUpdated, onRefetchRollState, onIssueSaved }
}
