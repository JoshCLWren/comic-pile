import { useCallback, useMemo } from 'react'
import { queryClient } from '../../query/queryClient'
import { queryKeys } from '../../query/queryKeys'
import { readRollSnoozes } from '../../services/api-roll'
import { useRollPendingSelection } from '../../state/rollPendingSelection'

/**
 * Sessionless Roll state the Queue reads: the pending roll from the
 * browser-owned pending selection (#6494) and the snoozed series from the
 * browser snooze cookie. No server aggregate read is involved.
 */
export interface QueueRollState {
  pending_thread_id: number | null
  /** Complete set of snoozed series ids (browser cookie). */
  snoozed_thread_ids: number[]
}

interface UseRollPendingSyncParams {
  refetchQueue: () => Promise<void>
}

interface UseRollPendingSyncResult {
  rollState: QueueRollState
  onUpdated: () => Promise<void>
  onRefetchRollState: () => Promise<void>
}

export function useRollPendingSync({
  refetchQueue,
}: UseRollPendingSyncParams): UseRollPendingSyncResult {
  const selection = useRollPendingSelection()

  const rollState = useMemo<QueueRollState>(() => ({
    pending_thread_id: selection?.threadId ?? null,
    snoozed_thread_ids: readRollSnoozes(),
  }), [selection])

  const refreshRollResources = useCallback(async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
      queryClient.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
      queryClient.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    ])
  }, [])

  const onUpdated = useCallback(async () => {
    await refetchQueue()
    await refreshRollResources()
  }, [refetchQueue, refreshRollResources])

  const onRefetchRollState = useCallback(async () => {
    await refreshRollResources()
  }, [refreshRollResources])

  return { rollState, onUpdated, onRefetchRollState }
}
