import { useCallback, useContext, useMemo } from 'react'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { queryClient } from '../../query/queryClient'
import { AuthContext } from '../../contexts/AuthContext'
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
   * Explicit partition key for the browser-owned pending store. Callers omit it
   * and the hook derives the signed-in user's id (auth first, Bootstrap's user
   * id while auth settles), so the Queue cannot key the store differently from
   * the Roll page.
   */
  userId?: RollPendingUserId
  refetchQueue: () => Promise<void>
}

interface UseRollPendingSyncResult {
  /** Partition key the browser-owned pending store is read for. */
  userId: RollPendingUserId
  /** Clears the pending selection only when it names this issue. */
  clearPendingForIssue: (issueId: number) => void
  rollState: QueueRollState | undefined
  onUpdated: () => Promise<void>
  onRefetchRollState: () => Promise<void>
}

export function useRollPendingSync({
  rollBootstrap,
  userId,
  refetchQueue,
}: UseRollPendingSyncParams): UseRollPendingSyncResult {
  const auth = useContext(AuthContext)
  const resolvedUserId = userId !== undefined ? userId : auth?.user?.id ?? rollBootstrap?.user_id ?? null

  // Browser-owned pending selection (#6493): the store is the pending source
  // of truth for both Roll and Queue. A null selection means nothing is
  // pending, which is authoritative.
  const pendingSelection = useRollPendingSelection(resolvedUserId)

  const clearPendingForIssue = useCallback(
    (issueId: number) => { clearRollPendingSelectionForIssue(resolvedUserId, issueId) },
    [resolvedUserId],
  )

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

  return { userId: resolvedUserId, clearPendingForIssue, rollState, onUpdated, onRefetchRollState }
}
